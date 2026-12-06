use super::{ApiError, Reply, service};
use crate::{
    dtos::{ComposeAddressDto, ComposeEditDto, ComposeSendRequestDto},
    message::{compose_request_fingerprint, execute_prepared_send, save_draft_snapshot_checked},
};
use mailbox_backends::OutboundMessage;
use mailbox_core::{Account, AppConfig, AppPaths, EmailAddress, ProtocolKind};
use serde_json::json;
use uuid::Uuid;

pub(super) struct Frozen {
    pub(super) account: Account,
    pub(super) source: Option<Uuid>,
    pub(super) source_ref: Option<String>,
    pub(super) message: OutboundMessage,
    pub(super) edit: Option<ComposeEditDto>,
}

impl Frozen {
    pub(super) fn save(&self) -> Reply {
        crate::require_app_unlocked().map_err(service)?;
        let paths = crate::platform::app_paths().map_err(service)?;
        let store = crate::open_mailbox_store_for_command(&paths).map_err(service)?;
        let config = AppConfig::load_from_paths(&paths).map_err(service)?;
        crate::require_account_server_write(&store, &config, self.account.id).map_err(service)?;
        if let Some(source) = self.source
            && (self.source_ref != store.message_body_ref(source).map_err(service)?
                || store.draft_edit_is_blocked(source).map_err(service)?
                || store
                    .folder_by_id(store.message_envelope(source).map_err(service)?.folder_id)
                    .map_err(service)?
                    .special_use
                    != Some(mailbox_core::SpecialUse::Drafts))
        {
            return Err(ApiError::new(
                "DRAFT_CHANGED",
                "The source draft changed after the request.",
            ));
        }
        crate::require_smtp_compose_account(&self.account).map_err(service)?;
        let result = save_draft_snapshot_checked(
            &store,
            &paths,
            &self.account,
            &self.message,
            self.source,
            self.edit.as_ref(),
            None,
            self.source_ref.as_deref(),
        )
        .map_err(service)?;
        Ok(
            json!({"status":"saved_draft","draftId":result.draft_message_id,"operationId":result.queued_sync_operation_id}),
        )
    }

    pub(super) fn summary(&self) -> crate::agent_api::ConfirmationSummary {
        fn address(value: &EmailAddress) -> String {
            value
                .display_name
                .as_ref()
                .filter(|name| !name.is_empty())
                .map_or_else(
                    || value.address.clone(),
                    |name| format!("{name} <{}>", value.address),
                )
        }
        let message = &self.message;
        crate::agent_api::ConfirmationSummary::Send {
            from: format!("{} · {}", self.account.email, address(&message.from)),
            to: message.to.iter().map(address).collect(),
            cc: message.cc.iter().map(address).collect(),
            bcc: message.bcc.iter().map(address).collect(),
            subject: message.subject.clone(),
            body: message.text_body.clone(),
            html: message.html_body.clone(),
            attachments: message
                .attachments
                .iter()
                .map(|file| file.filename.clone())
                .collect(),
        }
    }

    pub(super) async fn send(self, id: Uuid) -> Reply {
        let result = crate::sync_commands::run_blocking(move || async move {
            crate::require_app_unlocked()?;
            crate::network_policy::require_network_access_str()?;
            let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
            let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
            let store = crate::open_mailbox_store_for_command(&paths)?;
            let account = store
                .account_by_id(self.account.id)
                .map_err(|error| error.to_string())?
                .filter(|account| {
                    account.email == self.account.email && account.protocol == self.account.protocol
                })
                .ok_or_else(|| "ACCOUNT_CHANGED".to_owned())?;
            crate::require_account_send_enabled(&store, &account)?;
            if account.protocol == ProtocolKind::TempEmail {
                if account.display_name != self.account.display_name
                    || account.status != mailbox_core::AccountStatus::Active
                {
                    return Err("ACCOUNT_CHANGED".to_owned());
                }
                let message = self.message;
                let request = ComposeSendRequestDto {
                    send_intent_id: Some(id.to_string()),
                    confirm_previous_not_sent: false,
                    check_intent_only: false,
                    account_id: account.id.to_string(),
                    identity_id: None,
                    apply_signature: Some(false),
                    to: message
                        .to
                        .into_iter()
                        .map(|to| ComposeAddressDto {
                            address: to.address,
                            display_name: to.display_name,
                        })
                        .collect(),
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: message.subject,
                    text_body: message.text_body,
                    html_body: message.html_body,
                    attachments: Vec::new(),
                    request_read_receipt: false,
                    draft_message_id: None,
                    compose_edit: None,
                };
                return crate::compose_send_via_temp_mail(account.id, &account, request).await;
            }
            let fingerprint = compose_request_fingerprint(&self.message)?;
            // 使用被冻结时的引用，保全等待确认期间被再次编辑的草稿。
            execute_prepared_send(
                store,
                &paths,
                &config,
                &account,
                self.message,
                self.source,
                id,
                &fingerprint,
                self.source_ref.as_deref(),
            )
            .await
        })
        .await
        .map_err(service)?;
        Ok(
            json!({"status":"sent","messageId":result.message_id,"receiptId":result.receipt_id,"confirmationId":id}),
        )
    }
}
