// message/search 子领域的 helper 函数，从 message.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn resolve_visible_folder_scopes(
    store: &MailboxStore,
    search: &mut mailbox_storage::AdvancedSearchQuery,
) -> Result<(), AppError> {
    if search.folder_names.is_empty() {
        return Ok(());
    }
    let mut folders = Vec::new();
    for account in store.list_accounts()? {
        if search.account_id.is_none_or(|id| id == account.id) {
            folders.extend(store.list_folders(account.id)?);
        }
    }
    let chinese = crate::folder::presentation::present(&folders, true);
    let english = crate::folder::presentation::present(&folders, false);
    for name in std::mem::take(&mut search.folder_names) {
        let name = name.to_lowercase();
        let matches = |value: &str| value.to_lowercase() == name;
        let mut ids: Vec<_> = folders
            .iter()
            .filter(|folder| {
                matches(&folder.name)
                    || matches(&folder.path)
                    || [&chinese[&folder.id], &english[&folder.id]]
                        .into_iter()
                        .any(|display| matches(&display.name) || matches(&display.label()))
            })
            .map(|folder| folder.id)
            .collect();
        ids.sort_unstable();
        search.folder_display_scopes.push(ids);
    }
    Ok(())
}

pub(crate) fn search_hit_field_as_str(field: SearchHitField) -> &'static str {
    match field {
        SearchHitField::Subject => "subject",
        SearchHitField::Body => "body",
        SearchHitField::Sender => "sender",
        SearchHitField::Recipients => "recipients",
        SearchHitField::AttachmentName => "attachment_name",
    }
}

pub(crate) fn remote_resource_kind_as_str(kind: RemoteResourceKind) -> &'static str {
    match kind {
        RemoteResourceKind::Image => "image",
        RemoteResourceKind::Stylesheet => "stylesheet",
        RemoteResourceKind::CssUrl => "css_url",
        RemoteResourceKind::Iframe => "iframe",
        RemoteResourceKind::Other => "other",
    }
}

pub(crate) fn recipient_index_text(draft: &OutboundMessage) -> String {
    mailbox_storage::join_search_values(
        draft
            .to
            .iter()
            .chain(draft.cc.iter())
            .chain(draft.bcc.iter())
            .map(|address| address.address.as_str()),
    )
}

pub(crate) fn attachment_index_text(draft: &OutboundMessage) -> String {
    mailbox_storage::join_search_values(
        draft
            .attachments
            .iter()
            .map(|attachment| attachment.filename.as_str()),
    )
}

pub(crate) fn current_epoch_secs() -> Result<i64, AppError> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| AppError::Internal {
            code: "SYSTEM_TIME_BEFORE_EPOCH".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
    i64::try_from(duration.as_secs()).map_err(|_| {
        AppError::validation(
            "SYSTEM_TIME_OUT_OF_RANGE",
            "current time exceeds supported epoch second range",
        )
    })
}

pub(crate) fn parse_search_sort(value: &str) -> Result<SearchSort, String> {
    match value {
        "relevance" => Ok(SearchSort::Relevance),
        "created_desc" | "time_desc" => Ok(SearchSort::CreatedDesc),
        "created_asc" | "time_asc" => Ok(SearchSort::CreatedAsc),
        "sender" => Ok(SearchSort::Sender),
        "subject" => Ok(SearchSort::Subject),
        other => Err(format!("unknown search sort: {other}")),
    }
}

pub(crate) fn suspicious_link_reason_as_str(reason: SuspiciousLinkReason) -> &'static str {
    match reason {
        SuspiciousLinkReason::DisplayDomainMismatch => "display_domain_mismatch",
        SuspiciousLinkReason::IpAddressHost => "ip_address_host",
        SuspiciousLinkReason::PunycodeHost => "punycode_host",
        SuspiciousLinkReason::KnownShortener => "known_shortener",
        SuspiciousLinkReason::MalformedUrl => "malformed_url",
        SuspiciousLinkReason::ObfuscatedUrl => "obfuscated_url",
    }
}
