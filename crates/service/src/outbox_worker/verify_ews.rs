use super::*;

impl AppOutboxExecutor {
    pub(super) async fn reconcile_ews_move(
        &self,
        operation: &OutboxOperation,
    ) -> OutboxReconciliationResult {
        self.verify_ews_move(operation)
            .await
            .unwrap_or_else(|reason| OutboxReconciliationResult::Unknown {
                reason_code: reason.to_owned(),
            })
    }

    async fn verify_ews_move(
        &self,
        operation: &OutboxOperation,
    ) -> Result<OutboxReconciliationResult, &'static str> {
        let PlannedOutboxAction::Move {
            message_id,
            target_folder_id,
        } = plan_outbox_action(operation).map_err(|_| "OUTBOX_PAYLOAD_INVALID")?
        else {
            return Err("UNSUPPORTED_RECONCILIATION");
        };
        let folder_path = self
            .ews_folder_path(operation.account_id, target_folder_id)
            .map_err(|_| "EWS_TARGET_FOLDER_MISSING")?;
        let (distinguished, target) =
            crate::ews_sync::ews_move_target_from_folder_path(&folder_path)
                .map_err(|_| "EWS_TARGET_FOLDER_INVALID")?;
        let (endpoint, auth) = self
            .ews_connection(operation.account_id)
            .map_err(|_| "EWS_CONNECTION_UNAVAILABLE")?;
        let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint))
            .map_err(|_| "EWS_CLIENT_UNAVAILABLE")?;
        let expected_parent = match (target, distinguished) {
            (Some(id), _) => id,
            (_, Some(name)) => client
                .distinguished_folder_identity(&auth, &name)
                .await
                .map_err(|_| "EWS_TARGET_PARENT_UNPROVABLE")?,
            _ => return Err("EWS_TARGET_PARENT_UNPROVABLE"),
        };
        let payload: serde_json::Value =
            serde_json::from_str(&operation.payload_json).map_err(|_| "OUTBOX_PAYLOAD_INVALID")?;
        let item_id = self.ews_item_id_for_message(message_id).ok();
        let recorded = payload["confirmed_ews_item_id"]
            .as_str()
            .filter(|id| !id.is_empty());
        if let Some(id) = recorded.or(item_id.as_deref()) {
            match client.get_item_identity(&auth, id).await {
                Ok(identity) if identity.item_id == id => {
                    if identity.parent_folder_id == expected_parent {
                        return Ok(if item_id.as_deref() == Some(id) {
                            OutboxReconciliationResult::KnownDone
                        } else {
                            OutboxReconciliationResult::KnownEwsMove {
                                message_id,
                                previous_item_id: item_id,
                                item_id: identity.item_id,
                            }
                        });
                    }
                    if let Some(source) = payload["move_source_folder_id"]
                        .as_str()
                        .and_then(|source| Uuid::parse_str(source).ok())
                        .and_then(|source| self.ews_folder_path(operation.account_id, source).ok())
                        .and_then(|path| {
                            crate::ews_sync::ews_move_target_from_folder_path(&path).ok()
                        })
                    {
                        let remote_source = match source {
                            (_, Some(id)) => Some(id),
                            (Some(name), _) => client
                                .distinguished_folder_identity(&auth, &name)
                                .await
                                .ok(),
                            _ => None,
                        };
                        if remote_source.as_ref() == Some(&identity.parent_folder_id) {
                            return Err("EWS_MOVE_STILL_IN_SOURCE");
                        }
                    }
                    return Err("EWS_MOVE_PARENT_MISMATCH");
                }
                Err(AppError::NotFound { code, .. }) if code == "EWS_ITEM_NOT_FOUND" => {}
                _ => return Err("EWS_GET_ITEM_FAILED"),
            }
        }
        let exact = self.move_message_rfc_id(operation.account_id, message_id)?;
        let candidates = client
            .find_move_candidates(&auth, &expected_parent, &exact)
            .await
            .map_err(|_| "EWS_MOVE_TARGET_LOOKUP_FAILED")?;
        let [candidate] = candidates.as_slice() else {
            return Err(if candidates.is_empty() {
                "EWS_ITEM_NOT_FOUND"
            } else {
                "EWS_MOVE_TARGET_AMBIGUOUS"
            });
        };
        if candidate.internet_message_id.as_deref().map(str::trim) != Some(exact.as_str()) {
            return Err("EWS_MOVE_TARGET_IDENTITY_MISMATCH");
        }
        Ok(OutboxReconciliationResult::KnownEwsMove {
            message_id,
            previous_item_id: item_id,
            item_id: candidate.item_id.clone(),
        })
    }

    fn move_message_rfc_id(
        &self,
        account_id: Uuid,
        message_id: Uuid,
    ) -> Result<String, &'static str> {
        let (rfc_id, body_ref) = {
            let store = self.store.lock().map_err(|_| "OUTBOX_STORE_LOCK")?;
            store
                .message_envelope(message_id)
                .ok()
                .filter(|envelope| envelope.account_id == account_id)
                .ok_or("EWS_MOVE_MESSAGE_ID_UNAVAILABLE")?;
            let (local_rfc_id, _) = store
                .message_reply_reference(message_id)
                .map_err(|_| "EWS_MOVE_MESSAGE_ID_UNAVAILABLE")?;
            let reference = if local_rfc_id.is_none() {
                store.message_body_ref(message_id).ok().flatten()
            } else {
                None
            };
            (local_rfc_id, reference)
        };
        let rfc_id = rfc_id.or_else(|| {
            let reference = body_ref.filter(|reference| !reference.starts_with("ews-item:"))?;
            let paths = AppPaths::default_paths().ok()?;
            let raw = mailbox_storage::BlobStore::open_app_blobs(&paths)
                .ok()?
                .read(&reference)
                .ok()?;
            let message = mail_parser::MessageParser::default().parse(&raw)?;
            message.message_id().map(str::to_owned)
        });
        let rfc_id = rfc_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or("EWS_MOVE_MESSAGE_ID_UNAVAILABLE")?;
        Ok(format!(
            "<{}>",
            rfc_id.trim_start_matches('<').trim_end_matches('>')
        ))
    }
}
