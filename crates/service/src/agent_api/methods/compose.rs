mod frozen;

use super::{Api, ApiError, Reply, parse, read, service};
use crate::{
    dtos::{ComposeAddressDto, ComposeEditDto, ComposeSendRequestDto},
    message::rebuild_outbound_with_editor,
    platform,
    sync_commands::{MessageBodyRequestDto, message_get_body},
};
use frozen::Frozen;
use mailbox_backends::OutboundMessage;
use mailbox_core::{AppConfig, EmailAddress, ProtocolKind, SpecialUse};
use serde::Deserialize;
use serde_json::Value;
use std::{fmt::Write as _, sync::Arc};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(untagged)]
enum Address {
    Plain(String),
    Named {
        address: String,
        #[serde(rename = "displayName")]
        display_name: Option<String>,
    },
}

impl Address {
    fn to_dto(&self) -> ComposeAddressDto {
        match self {
            Self::Plain(address) => ComposeAddressDto {
                address: address.clone(),
                display_name: None,
            },
            Self::Named {
                address,
                display_name,
            } => ComposeAddressDto {
                address: address.clone(),
                display_name: display_name.clone(),
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Draft {
    #[serde(rename = "draftId")]
    source_id: Option<Uuid>,
    account_id: Option<Uuid>,
    identity_id: Option<Uuid>,
    to: Option<Vec<Address>>,
    cc: Option<Vec<Address>>,
    bcc: Option<Vec<Address>>,
    subject: Option<String>,
    text_body: Option<String>,
    reply_to_message_id: Option<Uuid>,
    forward_message_id: Option<Uuid>,
    #[serde(rename = "timeoutSec")]
    _timeout_sec: Option<u64>,
    #[serde(rename = "requestId")]
    _request_id: Option<String>,
}

struct Citation {
    original: mailbox_core::MessageEnvelope,
    quoted: String,
    reply_to: Vec<EmailAddress>,
    reply: bool,
    references: (Option<String>, Option<String>),
}

async fn citation(draft: &Draft) -> Result<Option<Citation>, ApiError> {
    let (id, reply) = match (draft.reply_to_message_id, draft.forward_message_id) {
        (Some(id), None) => (id, true),
        (None, Some(id)) => (id, false),
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => return Err(ApiError::invalid()),
    };
    let original = read::db(move |store| store.message_envelope(id)).await?;
    let body = message_get_body(MessageBodyRequestDto {
        message_id: id.to_string(),
        request_id: None,
    })
    .await
    .map_err(service)?;
    let mut quoted = format!(
        "\n\n> {} <{}>\n> {}",
        original.from.display_name.as_deref().unwrap_or(""),
        original.from.address,
        original.subject
    );
    for line in body.text.lines() {
        let _ = write!(&mut quoted, "\n> {line}");
    }
    let reply_to = body
        .reply_headers
        .map(|headers| headers.reply_to)
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| vec![original.from.clone()]);
    let references = read::db(move |store| store.message_reply_reference(id)).await?;
    Ok(Some(Citation {
        original,
        quoted,
        reply_to,
        reply,
        references,
    }))
}

fn add_citation(
    message: &mut OutboundMessage,
    citation: Citation,
    choose_to: bool,
    choose_subject: bool,
) {
    if choose_subject {
        let prefix = if citation.reply { "Re" } else { "Fwd" };
        message.subject = format!("{prefix}: {}", citation.original.subject);
    }
    if citation.reply && choose_to {
        message.to = citation.reply_to;
    }
    if let Some(id) = citation.references.0.as_deref().and_then(message_id) {
        let id = format!("<{id}>");
        let mut references = citation
            .references
            .1
            .as_deref()
            .unwrap_or_default()
            .split_ascii_whitespace()
            .filter_map(message_id)
            .map(|reference| format!("<{reference}>"))
            .collect::<Vec<_>>();
        if references.last() != Some(&id) {
            references.push(id.clone());
        }
        message.extra_headers.retain(|(name, _)| {
            !name.eq_ignore_ascii_case("In-Reply-To") && !name.eq_ignore_ascii_case("References")
        });
        message.extra_headers.extend([
            ("In-Reply-To".into(), id),
            ("References".into(), references.join(" ")),
        ]);
    }
    message.text_body.push_str(&citation.quoted);
    message.html_body = None;
}

fn message_id(raw: &str) -> Option<&str> {
    let id = raw.trim().trim_matches(['<', '>']);
    (!id.is_empty()
        && !id
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>')))
    .then_some(id)
}

#[allow(
    clippy::too_many_lines,
    reason = "按顺序验证草稿、叠加字段、冻结快照并预检"
)]
fn freeze(draft: &Draft, citation: Option<Citation>, sending: bool) -> Result<Frozen, ApiError> {
    crate::require_app_unlocked().map_err(service)?;
    let paths = crate::platform::app_paths().map_err(service)?;
    let store = crate::open_mailbox_store_for_command(&paths).map_err(service)?;
    let mut source_ref = None;
    let mut prior = None;
    let account_id = if let Some(id) = draft.source_id {
        let envelope = store.message_envelope(id).map_err(service)?;
        let folder = store.folder_by_id(envelope.folder_id).map_err(service)?;
        if folder.special_use != Some(SpecialUse::Drafts)
            || draft
                .account_id
                .is_some_and(|account| account != envelope.account_id)
            || store.draft_edit_is_blocked(id).map_err(service)?
        {
            return Err(ApiError::new(
                "DRAFT_UNAVAILABLE",
                "The draft cannot be edited or sent.",
            ));
        }
        source_ref = store.message_body_ref(id).map_err(service)?;
        prior = Some(rebuild_outbound_with_editor(&store, &paths, id).map_err(service)?);
        if source_ref != store.message_body_ref(id).map_err(service)? {
            return Err(ApiError::new(
                "DRAFT_CHANGED",
                "The source draft changed while being read.",
            ));
        }
        envelope.account_id
    } else {
        draft.account_id.ok_or_else(ApiError::invalid)?
    };
    let account = store
        .account_by_id(account_id)
        .map_err(service)?
        .ok_or_else(|| {
            ApiError::new("ACCOUNT_NOT_FOUND", "The specified account was not found.")
        })?;
    let prior_edit = prior.as_ref().and_then(|(_, edit)| edit.as_ref());
    let identity = draft
        .identity_id
        .or_else(|| prior_edit.and_then(|edit| edit.identity_id));
    let identity = crate::select_compose_identity(
        &store,
        account_id,
        identity.as_ref().map(Uuid::to_string).as_deref(),
    )
    .map_err(service)?;
    let request = ComposeSendRequestDto {
        send_intent_id: None,
        confirm_previous_not_sent: false,
        check_intent_only: false,
        account_id: account_id.to_string(),
        identity_id: Some(identity.id.to_string()),
        apply_signature: Some(false),
        to: draft
            .to
            .as_ref()
            .map_or_else(Vec::new, |rows| rows.iter().map(Address::to_dto).collect()),
        cc: draft
            .cc
            .as_ref()
            .map_or_else(Vec::new, |rows| rows.iter().map(Address::to_dto).collect()),
        bcc: draft
            .bcc
            .as_ref()
            .map_or_else(Vec::new, |rows| rows.iter().map(Address::to_dto).collect()),
        subject: draft.subject.clone().unwrap_or_default(),
        text_body: draft.text_body.clone().unwrap_or_default(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        draft_message_id: draft.source_id.map(|id| id.to_string()),
        compose_edit: None,
    };
    let candidate = request
        .into_outbound_message(&account, &identity)
        .map_err(service)?;
    let (mut message, mut edit, new) = match prior {
        Some((mut previous, edit)) => {
            if draft.identity_id.is_some() {
                previous.from = candidate.from;
            }
            if draft.to.is_some() {
                previous.to = candidate.to;
            }
            if draft.cc.is_some() {
                previous.cc = candidate.cc;
            }
            if draft.bcc.is_some() {
                previous.bcc = candidate.bcc;
            }
            if draft.subject.is_some() {
                previous.subject = candidate.subject;
            }
            if draft.text_body.is_some() {
                previous.text_body = candidate.text_body;
                previous.html_body = None;
            }
            (previous, edit, false)
        }
        None => (candidate, None, true),
    };
    let mut new_citation = None;
    if let Some(citation) = citation {
        new_citation = Some(citation.quoted.clone());
        add_citation(
            &mut message,
            citation,
            draft.to.is_none(),
            draft.subject.is_none(),
        );
    } else if draft.text_body.is_some()
        && let Some(prior_edit) = &edit
        && prior_edit.include_quoted_text
    {
        message.text_body.push_str(&prior_edit.quoted_suffix);
    }
    let edit = edit.get_or_insert(ComposeEditDto {
        version: 1,
        include_quoted_text: false,
        quoted_suffix: String::new(),
        identity_id: None,
    });
    edit.identity_id = Some(identity.id);
    if let Some(quoted) = new_citation {
        edit.include_quoted_text = true;
        edit.quoted_suffix = quoted;
    }
    let config = AppConfig::load_from_paths(&paths).map_err(service)?;
    if sending {
        crate::require_account_send_enabled(&store, &account).map_err(service)?;
        if new && account.protocol != ProtocolKind::TempEmail {
            message = crate::apply_identity_signature(&store, account_id, &identity, message)
                .map_err(service)?;
        }
        if account.protocol == ProtocolKind::TempEmail {
            if account.status != mailbox_core::AccountStatus::Active
                || message.to.len() != 1
                || !(message.cc.is_empty()
                    && message.bcc.is_empty()
                    && message.attachments.is_empty()
                    && message.extra_headers.is_empty())
            {
                return Err(ApiError::new(
                    "UNSUPPORTED_COMPOSE",
                    "Temporary mail supports one recipient and no attachments or reply headers.",
                ));
            }
            message.from = EmailAddress {
                address: account.email.clone(),
                display_name: Some(account.display_name.clone()),
            };
            if message.subject.trim().is_empty() {
                message.subject = "(no subject)".into();
            }
            crate::compose_policy_allows_recipients(&account, &config, &message)
                .map_err(service)?;
        } else {
            crate::preflight_compose_send(&account, &config, &message).map_err(service)?;
        }
    } else {
        crate::require_smtp_compose_account(&account).map_err(service)?;
        crate::account_allows_server_write_operations(&account, &config).map_err(service)?;
    }
    Ok(Frozen {
        account,
        source: draft.source_id,
        source_ref,
        message,
        edit: Some(edit.clone()),
    })
}

pub(super) async fn save(draft: Draft) -> Reply {
    let citation = citation(&draft).await?;
    platform::spawn_blocking(move || freeze(&draft, citation, false)?.save())
        .await
        .map_err(service)?
}

pub(super) async fn send(api: &Arc<Api>, params: Value) -> Reply {
    let draft: Draft = parse(params.clone())?;
    super::super::confirm::request(api, "messages.send", &params, async move {
        let source = citation(&draft).await?;
        let frozen = platform::spawn_blocking(move || freeze(&draft, source, true))
            .await
            .map_err(service)??;
        Ok((frozen.summary(), move |choice, id| async move {
            if choice == super::super::ConfirmationDecision::SaveDraft {
                return platform::spawn_blocking(move || frozen.save())
                    .await
                    .map_err(service)?;
            }
            frozen.send(id).await
        }))
    })
    .await
}
