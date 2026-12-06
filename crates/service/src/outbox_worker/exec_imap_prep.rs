use super::*;

impl AppOutboxExecutor {
    pub(crate) fn prepare_imap_append_job(
        &self,
        operation: &OutboxOperation,
        message_id: Uuid,
        folder_id: Uuid,
    ) -> AppResult<ImapAppendJob> {
        let guard = self.store.lock().map_err(|error| AppError::Internal {
            code: "OUTBOX_STORE_LOCK".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
        let account = load_account(&guard, operation.account_id)
            .map_err(|error| AppError::validation("OUTBOX_ACCOUNT_MISSING", error.clone()))?;
        if account.protocol != ProtocolKind::ImapSmtp {
            return Err(AppError::validation(
                "OUTBOX_APPEND_IMAP_ONLY",
                "IMAP draft append requires ImapSmtp account",
            ));
        }
        if self.policy_blocks_write(&account.email) {
            return Err(AppError::validation(
                "OUTBOX_READ_ONLY",
                "account policy blocks server message writes",
            ));
        }
        let folder = guard
            .folder_by_id(folder_id)
            .map_err(|error| AppError::Internal {
                code: "OUTBOX_DRAFT_FOLDER".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
        let paths = AppPaths::default_paths().map_err(|error| AppError::Internal {
            code: "OUTBOX_APP_PATHS".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        let draft =
            crate::rebuild_outbound_from_draft(&guard, &paths, message_id).map_err(|error| {
                AppError::Internal {
                    code: "OUTBOX_DRAFT_REBUILD".to_owned(),
                    message: error,
                    retryable: true,
                }
            })?;
        let rfc822 = build_mime_message(&draft).map_err(|error| AppError::Internal {
            code: "OUTBOX_DRAFT_MIME".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        let replace = crate::draft_replace_imap_uid(
            &guard,
            &paths,
            operation.account_id,
            folder_id,
            message_id,
        );
        let server_config = load_or_infer_server_config(&guard, &account)
            .map_err(|error| AppError::validation("OUTBOX_SERVER_CONFIG", error.clone()))?;
        let credentials =
            resolve_imap_credentials_fresh(operation.account_id, &account).map_err(|error| {
                AppError::Auth {
                    code: "OUTBOX_CREDENTIALS".to_owned(),
                    message: error.clone(),
                    retryable: true,
                }
            })?;
        let client =
            build_imap_client(operation.account_id, &server_config, &guard).map_err(|error| {
                AppError::Network {
                    code: "OUTBOX_IMAP_CLIENT".to_owned(),
                    message: error.clone(),
                    retryable: true,
                }
            })?;
        Ok(ImapAppendJob {
            username: login_username(&account, &server_config),
            secret: credentials.secret,
            kind: credentials.secret_kind,
            client,
            mailbox: folder.path,
            rfc822,
            replace: replace.map(|mapping| (mapping.uid, mapping.uid_validity)),
            message_id,
            folder_id,
        })
    }

    pub(crate) fn prepare_imap_copy_job(
        &self,
        operation: &OutboxOperation,
        source_message_id: Uuid,
        target_folder_id: Uuid,
        new_message_id: Option<Uuid>,
    ) -> AppResult<Option<ImapCopyJob>> {
        let guard = self.store.lock().map_err(|error| AppError::Internal {
            code: "OUTBOX_STORE_LOCK".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
        let account = load_account(&guard, operation.account_id)
            .map_err(|error| AppError::validation("OUTBOX_ACCOUNT_MISSING", error.clone()))?;
        if account.protocol != ProtocolKind::ImapSmtp {
            return Err(AppError::validation(
                "OUTBOX_COPY_IMAP_ONLY",
                "IMAP copy server write-back requires ImapSmtp account",
            ));
        }
        if self.policy_blocks_write(&account.email) {
            return Err(AppError::validation(
                "OUTBOX_READ_ONLY",
                "account policy blocks server message writes",
            ));
        }
        if new_message_id
            .and_then(|id| guard.imap_uid_by_message_id(id).ok().flatten())
            .is_some()
        {
            return Ok(None);
        }
        let mapping = guard
            .imap_uid_by_message_id(source_message_id)
            .map_err(|error| AppError::Internal {
                code: "OUTBOX_IMAP_UID_LOOKUP".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?
            .ok_or_else(|| {
                AppError::validation(
                    "OUTBOX_IMAP_UID_MISSING",
                    "source message has no IMAP UID mapping",
                )
            })?;
        let source_folder =
            guard
                .folder_by_id(mapping.folder_id)
                .map_err(|error| AppError::Internal {
                    code: "OUTBOX_SOURCE_FOLDER".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                })?;
        let target_folder =
            guard
                .folder_by_id(target_folder_id)
                .map_err(|error| AppError::Internal {
                    code: "OUTBOX_TARGET_FOLDER".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                })?;
        let server_config = load_or_infer_server_config(&guard, &account)
            .map_err(|error| AppError::validation("OUTBOX_SERVER_CONFIG", error.clone()))?;
        let credentials =
            resolve_imap_credentials_fresh(operation.account_id, &account).map_err(|error| {
                AppError::Auth {
                    code: "OUTBOX_CREDENTIALS".to_owned(),
                    message: error.clone(),
                    retryable: true,
                }
            })?;
        let client =
            build_imap_client(operation.account_id, &server_config, &guard).map_err(|error| {
                AppError::Network {
                    code: "OUTBOX_IMAP_CLIENT".to_owned(),
                    message: error.clone(),
                    retryable: true,
                }
            })?;
        Ok(Some(ImapCopyJob {
            username: login_username(&account, &server_config),
            secret: credentials.secret,
            kind: credentials.secret_kind,
            client,
            source_path: source_folder.path,
            target_path: target_folder.path,
            uid: mapping.uid,
        }))
    }
}
