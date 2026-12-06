use super::*;

impl AppOutboxExecutor {
    pub(crate) async fn replay_imap_folder_op(&self, operation: &OutboxOperation) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        let (username, secret, kind, client) = {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            let account = load_account(&guard, operation.account_id)
                .map_err(|error| AppError::validation("OUTBOX_ACCOUNT_MISSING", error.clone()))?;
            if account.protocol != ProtocolKind::ImapSmtp {
                return Err(AppError::validation(
                    "OUTBOX_FOLDER_IMAP_ONLY",
                    "create/rename/delete/subscribe folder server ops require IMAP",
                ));
            }
            if self.policy_blocks_write(&account.email) {
                return Err(AppError::validation(
                    "OUTBOX_READ_ONLY",
                    "account policy blocks server folder writes",
                ));
            }
            let server_config = load_or_infer_server_config(&guard, &account)
                .map_err(|error| AppError::validation("OUTBOX_SERVER_CONFIG", error.clone()))?;
            let credentials = resolve_imap_credentials_fresh(operation.account_id, &account)
                .map_err(|error| AppError::Auth {
                    code: "OUTBOX_CREDENTIALS".to_owned(),
                    message: error.clone(),
                    retryable: true,
                })?;
            let client = build_imap_client(operation.account_id, &server_config, &guard).map_err(
                |error| AppError::Network {
                    code: "OUTBOX_IMAP_CLIENT".to_owned(),
                    message: error.clone(),
                    retryable: true,
                },
            )?;
            let username = login_username(&account, &server_config);
            (
                username,
                credentials.secret,
                credentials.secret_kind,
                client,
            )
        };

        match action {
            PlannedOutboxAction::CreateFolder { path } => {
                client.create_folder(&username, &secret, &path, kind).await
            }
            PlannedOutboxAction::DeleteFolder { path } => {
                client.delete_folder(&username, &secret, &path, kind).await
            }
            PlannedOutboxAction::RenameFolder { from, to } => {
                client
                    .rename_folder(&username, &secret, &from, &to, kind)
                    .await
            }
            PlannedOutboxAction::SetFolderSubscription { path, subscribed } => {
                client
                    .set_subscription(&username, &secret, &path, subscribed, kind)
                    .await
            }
            _ => Err(AppError::validation(
                "OUTBOX_UNEXPECTED_FOLDER_ACTION",
                "expected create/delete/rename/subscribe folder action",
            )),
        }
    }

    pub(crate) async fn replay_imap_copy(&self, operation: &OutboxOperation) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        let PlannedOutboxAction::Copy {
            source_message_id,
            target_folder_id,
            new_message_id,
        } = action
        else {
            return Err(AppError::validation(
                "OUTBOX_UNEXPECTED_COPY",
                "expected Copy action",
            ));
        };
        let Some(job) = self.prepare_imap_copy_job(
            operation,
            source_message_id,
            target_folder_id,
            new_message_id,
        )?
        else {
            return Ok(());
        };
        let outcome = job
            .client
            .copy_uid_message(
                &job.username,
                &job.secret,
                &job.source_path,
                job.uid,
                &job.target_path,
                job.kind,
            )
            .await?;
        if let (Some(new_id), Some(new_uid), Some(uid_validity)) =
            (new_message_id, outcome.new_uid, outcome.uid_validity)
        {
            let guard = self.store.lock().map_err(|_| {
                mailbox_backends::imap::imap_write_outcome_unknown(
                    "COPY completed; local store unavailable",
                )
            })?;
            crate::persist_imap_uid_mapping(
                &guard,
                &ImapMessageUid {
                    account_id: operation.account_id,
                    folder_id: target_folder_id,
                    message_id: new_id,
                    uid_validity,
                    uid: new_uid,
                },
                None,
            )
            .map_err(|_| {
                mailbox_backends::imap::imap_write_outcome_unknown(
                    "COPY completed; UID map commit failed",
                )
            })?;
        }
        Ok(())
    }

    pub(crate) async fn replay_imap_delete(&self, operation: &OutboxOperation) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        let PlannedOutboxAction::Delete {
            mailbox_path, uid, ..
        } = action
        else {
            return Err(AppError::validation(
                "OUTBOX_UNEXPECTED_DELETE",
                "expected Delete action",
            ));
        };
        let (Some(mailbox_path), Some(uid)) = (mailbox_path, uid) else {
            return Ok(());
        };
        let (username, secret, kind, client) = {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            let account = load_account(&guard, operation.account_id)
                .map_err(|error| AppError::validation("OUTBOX_ACCOUNT_MISSING", error.clone()))?;
            if account.protocol != ProtocolKind::ImapSmtp {
                return Err(AppError::validation(
                    "OUTBOX_DELETE_IMAP_ONLY",
                    "IMAP delete server write-back requires ImapSmtp account",
                ));
            }
            if self.policy_blocks_write(&account.email) {
                return Err(AppError::validation(
                    "OUTBOX_READ_ONLY",
                    "account policy blocks server message writes",
                ));
            }
            let server_config = load_or_infer_server_config(&guard, &account)
                .map_err(|error| AppError::validation("OUTBOX_SERVER_CONFIG", error.clone()))?;
            let credentials = resolve_imap_credentials_fresh(operation.account_id, &account)
                .map_err(|error| AppError::Auth {
                    code: "OUTBOX_CREDENTIALS".to_owned(),
                    message: error.clone(),
                    retryable: true,
                })?;
            let client = build_imap_client(operation.account_id, &server_config, &guard).map_err(
                |error| AppError::Network {
                    code: "OUTBOX_IMAP_CLIENT".to_owned(),
                    message: error.clone(),
                    retryable: true,
                },
            )?;
            (
                login_username(&account, &server_config),
                credentials.secret,
                credentials.secret_kind,
                client,
            )
        };
        client
            .expunge_uid_message(&username, &secret, &mailbox_path, uid, kind)
            .await
    }

    pub(crate) async fn replay_imap_append_draft(
        &self,
        operation: &OutboxOperation,
    ) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        let PlannedOutboxAction::AppendDraft {
            message_id,
            folder_id,
        } = action
        else {
            return Err(AppError::validation(
                "OUTBOX_UNEXPECTED_APPEND_DRAFT",
                "expected AppendDraft action",
            ));
        };
        let job = self.prepare_imap_append_job(operation, message_id, folder_id)?;
        let outcome = job
            .client
            .append_rfc822_message(
                &job.username,
                &job.secret,
                &job.mailbox,
                &job.rfc822,
                job.replace,
                job.kind,
            )
            .await?;
        if let (Some(new_uid), Some(uid_validity)) = (outcome.new_uid, outcome.uid_validity) {
            let paths = AppPaths::default_paths().ok();
            let guard = self.store.lock().map_err(|_| {
                mailbox_backends::imap::imap_write_outcome_unknown(
                    "APPEND completed; local store unavailable",
                )
            })?;
            crate::persist_imap_uid_mapping(
                &guard,
                &ImapMessageUid {
                    account_id: operation.account_id,
                    folder_id: job.folder_id,
                    message_id: job.message_id,
                    uid_validity,
                    uid: new_uid,
                },
                paths.as_ref(),
            )
            .map_err(|_| {
                mailbox_backends::imap::imap_write_outcome_unknown(
                    "APPEND completed; UID map commit failed",
                )
            })?;
        } else {
            let paths = AppPaths::default_paths().map_err(|_| {
                mailbox_backends::imap::imap_write_outcome_unknown(
                    "APPEND completed; snapshot paths unavailable",
                )
            })?;
            let guard = self.store.lock().map_err(|_| {
                mailbox_backends::imap::imap_write_outcome_unknown(
                    "APPEND completed; local store unavailable",
                )
            })?;
            crate::record_draft_append_unconfirmed(&guard, &paths, job.message_id).map_err(
                |_| {
                    mailbox_backends::imap::imap_write_outcome_unknown(
                        "APPEND completed; unconfirmed marker commit failed",
                    )
                },
            )?;
        }
        Ok(())
    }
}
