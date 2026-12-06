use super::*;

impl AppOutboxExecutor {
    pub(crate) async fn replay_ews_move_folder(
        &self,
        operation: &OutboxOperation,
    ) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        let PlannedOutboxAction::MoveFolder {
            remote_folder_id,
            to_parent_kind,
            to_parent_remote_id,
        } = action
        else {
            return Err(AppError::validation(
                "OUTBOX_UNEXPECTED_MOVE_FOLDER",
                "expected MoveFolder action",
            ));
        };

        let (endpoint, auth) = self.ews_connection(operation.account_id)?;
        let client =
            EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(|error| {
                AppError::Network {
                    code: "OUTBOX_EWS_CLIENT".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                }
            })?;
        let to_parent = match to_parent_kind.as_str() {
            "root" | "" => None,
            "distinguished" => to_parent_remote_id
                .as_deref()
                .map(|id| ("distinguished", id)),
            _ => to_parent_remote_id.as_deref().map(|id| ("folder", id)),
        };
        client
            .move_folder(&auth, &remote_folder_id, to_parent)
            .await
    }

    pub(crate) async fn replay_ews_message_op(&self, operation: &OutboxOperation) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        match action {
            PlannedOutboxAction::SetFlags { message_id, patch } => {
                if patch.seen.is_none() && patch.flagged.is_none() {
                    if patch.custom_keywords.is_empty() && patch.remove_custom_keywords.is_empty() {
                        return Ok(());
                    }
                    return Err(AppError::validation(
                        "OUTBOX_EWS_KEYWORDS_UNSUPPORTED",
                        "Exchange flag write-back only supports read/flagged; IMAP keywords are not applied",
                    ));
                }
                let (endpoint, auth) = self.ews_connection(operation.account_id)?;
                let item_id = self.ews_item_id_for_message(message_id)?;
                let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(
                    |error| AppError::Network {
                        code: "OUTBOX_EWS_CLIENT".to_owned(),
                        message: error.to_string(),
                        retryable: true,
                    },
                )?;
                client
                    .update_item_flags(&auth, &item_id, "", patch.seen, patch.flagged)
                    .await
            }
            PlannedOutboxAction::Move {
                message_id,
                target_folder_id,
            } => {
                let (endpoint, auth) = self.ews_connection(operation.account_id)?;
                let item_id = self.ews_item_id_for_message(message_id)?;
                let folder_path = self.ews_folder_path(operation.account_id, target_folder_id)?;
                let (distinguished, folder_id) =
                    crate::ews_sync::ews_move_target_from_folder_path(&folder_path)
                        .map_err(|error| AppError::validation("OUTBOX_EWS_TARGET_FOLDER", error))?;
                let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(
                    |error| AppError::Network {
                        code: "OUTBOX_EWS_CLIENT".to_owned(),
                        message: error.to_string(),
                        retryable: true,
                    },
                )?;
                let new_item_id = client
                    .move_item(
                        &auth,
                        &item_id,
                        distinguished.as_deref(),
                        folder_id.as_deref(),
                    )
                    .await?;
                if !new_item_id.is_empty() {
                    let uncertain = || AppError::Network {
                        code: "EWS_WRITE_OUTCOME_UNKNOWN".to_owned(),
                        message:
                            "Exchange moved the item but the returned identity could not be saved"
                                .to_owned(),
                        retryable: false,
                    };
                    let guard = self.store.lock().map_err(|_| uncertain())?;
                    guard
                        .record_outbox_ews_move_identity(
                            operation.id,
                            operation.account_id,
                            &new_item_id,
                        )
                        .map_err(|_| uncertain())?;
                    guard
                        .set_ews_item_id(message_id, &new_item_id)
                        .map_err(|_| uncertain())?;
                }
                Ok(())
            }
            PlannedOutboxAction::Delete {
                ews_item_id,
                message_id,
                ..
            } => {
                let item_id = match ews_item_id.filter(|id| !id.is_empty()) {
                    Some(id) => id,
                    None => self.ews_item_id_for_message(message_id)?,
                };
                let (endpoint, auth) = self.ews_connection(operation.account_id)?;
                let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(
                    |error| AppError::Network {
                        code: "OUTBOX_EWS_CLIENT".to_owned(),
                        message: error.to_string(),
                        retryable: true,
                    },
                )?;
                client.delete_item(&auth, &item_id).await
            }
            _ => Err(AppError::validation(
                "OUTBOX_UNEXPECTED_EWS_MESSAGE_ACTION",
                "expected SetFlags, Move, or Delete for Exchange message write-back",
            )),
        }
    }

    pub(crate) async fn replay_ews_copy(&self, operation: &OutboxOperation) -> AppResult<()> {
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
        if let Some(new_id) = new_message_id.filter(|id| *id != source_message_id) {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            if guard.ews_item_id(new_id)?.is_some()
                && guard.message_envelope(new_id)?.account_id == operation.account_id
            {
                return Ok(());
            }
        }
        let (endpoint, auth) = self.ews_connection(operation.account_id)?;
        let source_item = self.ews_item_id_for_message(source_message_id)?;
        let folder_path = self.ews_folder_path(operation.account_id, target_folder_id)?;
        let (distinguished, folder_id) =
            crate::ews_sync::ews_move_target_from_folder_path(&folder_path)
                .map_err(|error| AppError::validation("OUTBOX_EWS_TARGET_FOLDER", error))?;
        let client =
            EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(|error| {
                AppError::Network {
                    code: "OUTBOX_EWS_CLIENT".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                }
            })?;
        let new_item_id = client
            .copy_item(
                &auth,
                &source_item,
                distinguished.as_deref(),
                folder_id.as_deref(),
            )
            .await?;
        if let Some(new_id) = new_message_id
            && !new_item_id.is_empty()
        {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            guard
                .set_ews_item_id(new_id, &new_item_id)
                .map_err(|error| AppError::Internal {
                    code: "OUTBOX_EWS_ITEM_UPDATE".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                })?;
        }
        Ok(())
    }

    pub(crate) async fn replay_ews_append_draft(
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
        let paths = AppPaths::default_paths().map_err(|error| AppError::Internal {
            code: "OUTBOX_APP_PATHS".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        let (rfc822, old_item_id) = {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            let account = load_account(&guard, operation.account_id)
                .map_err(|error| AppError::validation("OUTBOX_ACCOUNT_MISSING", error.clone()))?;
            if self.policy_blocks_write(&account.email) {
                return Err(AppError::validation(
                    "OUTBOX_READ_ONLY",
                    "account policy blocks server message writes",
                ));
            }
            let draft = crate::rebuild_outbound_from_draft(&guard, &paths, message_id).map_err(
                |error| AppError::Internal {
                    code: "OUTBOX_DRAFT_REBUILD".to_owned(),
                    message: error,
                    retryable: true,
                },
            )?;
            let rfc822 = build_mime_message(&draft).map_err(|error| AppError::Internal {
                code: "OUTBOX_DRAFT_MIME".to_owned(),
                message: error.to_string(),
                retryable: false,
            })?;
            let old_item_id = crate::draft_snapshot_ews_item_id(&guard, &paths, message_id)
                .ok()
                .flatten();
            (rfc822, old_item_id)
        };
        let folder_path = self.ews_folder_path(operation.account_id, folder_id)?;
        let (distinguished, remote_folder_id) =
            crate::ews_sync::ews_move_target_from_folder_path(&folder_path)
                .map_err(|error| AppError::validation("OUTBOX_EWS_TARGET_FOLDER", error))?;
        let (endpoint, auth) = self.ews_connection(operation.account_id)?;
        let client =
            EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(|error| {
                AppError::Network {
                    code: "OUTBOX_EWS_CLIENT".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                }
            })?;
        let new_item_id = client
            .create_item_save_draft(
                &auth,
                &rfc822,
                distinguished.as_deref(),
                remote_folder_id.as_deref(),
            )
            .await?;
        let recorded = {
            let guard = self.store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            crate::record_draft_ews_item_id(&guard, &paths, message_id, &new_item_id)
        };
        if let Err(error) = recorded {
            let cleaned = client.delete_item(&auth, &new_item_id).await.is_ok();
            return Err(AppError::Internal {
                code: "OUTBOX_EWS_DRAFT_ID_SAVE".to_owned(),
                message: error,
                retryable: cleaned,
            });
        }
        if let Some(old_id) = old_item_id
            && old_id != new_item_id
        {
            let _ = client.delete_item(&auth, &old_id).await;
        }
        Ok(())
    }
}
