use super::*;

impl AppOutboxExecutor {
    pub(crate) fn ews_connection(&self, account_id: Uuid) -> AppResult<(String, EwsAuth)> {
        let (endpoint, username, account) = {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            let account = load_account(&guard, account_id)
                .map_err(|error| AppError::validation("OUTBOX_ACCOUNT_MISSING", error.clone()))?;
            if account.protocol != ProtocolKind::Exchange {
                return Err(AppError::validation(
                    "OUTBOX_EWS_MESSAGE_ONLY",
                    "message server write-back via EWS requires Exchange account",
                ));
            }
            if self.policy_blocks_write(&account.email) {
                return Err(AppError::validation(
                    "OUTBOX_READ_ONLY",
                    "account policy blocks server message writes",
                ));
            }
            let (endpoint, username) =
                crate::ews_sync::resolve_ews_endpoint_and_user_pub(&guard, &account)
                    .map_err(|error| AppError::validation("OUTBOX_EWS_ENDPOINT", error))?;
            (endpoint, username, account)
        };
        let auth = crate::ews_sync::ews_auth_for_account(&account, username).map_err(|error| {
            AppError::Auth {
                code: "OUTBOX_EWS_CREDENTIALS".to_owned(),
                message: error,
                retryable: true,
            }
        })?;
        Ok((endpoint, auth))
    }

    pub(crate) fn ews_item_id_for_message(&self, message_id: Uuid) -> AppResult<String> {
        let guard = self.store.lock().map_err(|error| AppError::Internal {
            code: "OUTBOX_STORE_LOCK".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
        guard
            .ews_item_id(message_id)
            .map_err(|error| AppError::Internal {
                code: "OUTBOX_EWS_ITEM_LOOKUP".to_owned(),
                message: error.to_string(),
                retryable: false,
            })?
            .ok_or_else(|| {
                AppError::validation("OUTBOX_EWS_ITEM_MISSING", "message has no EWS item id")
            })
    }

    pub(crate) fn ews_folder_path(
        &self,
        account_id: Uuid,
        target_folder_id: Uuid,
    ) -> AppResult<String> {
        let guard = self.store.lock().map_err(|error| AppError::Internal {
            code: "OUTBOX_STORE_LOCK".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
        guard
            .list_folders(account_id)
            .map_err(|error| AppError::Internal {
                code: "OUTBOX_EWS_FOLDER_LIST".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?
            .into_iter()
            .find(|folder| folder.id == target_folder_id)
            .map(|folder| folder.path)
            .ok_or_else(|| {
                AppError::validation(
                    "OUTBOX_EWS_TARGET_FOLDER_MISSING",
                    "target folder not found for EWS write-back",
                )
            })
    }
}
