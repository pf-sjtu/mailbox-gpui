use super::*;

impl AppOutboxExecutor {
    pub(crate) async fn reconcile_remote_operation(
        &self,
        operation: &OutboxOperation,
    ) -> OutboxReconciliationResult {
        let result = match self.account_protocol(operation.account_id) {
            Some(ProtocolKind::Exchange) => return self.reconcile_ews_move(operation).await,
            Some(ProtocolKind::ImapSmtp) => self.reconcile_imap_flags(operation).await,
            _ => Err("UNSUPPORTED_RECONCILIATION"),
        };
        result.unwrap_or_else(|reason| OutboxReconciliationResult::Unknown {
            reason_code: reason.to_owned(),
        })
    }

    async fn reconcile_imap_flags(
        &self,
        operation: &OutboxOperation,
    ) -> Result<OutboxReconciliationResult, &'static str> {
        let PlannedOutboxAction::SetFlags { message_id, patch } =
            plan_outbox_action(operation).map_err(|_| "OUTBOX_PAYLOAD_INVALID")?
        else {
            return Err("UNSUPPORTED_RECONCILIATION");
        };
        if !patch.custom_keywords.is_empty()
            || !patch.remove_custom_keywords.is_empty()
            || (patch.seen.is_none() && patch.flagged.is_none())
        {
            return Err("UNSUPPORTED_RECONCILIATION");
        }
        let (mapping, folder, client, username, credentials) = {
            let store = self.store.lock().map_err(|_| "OUTBOX_STORE_LOCK")?;
            let account =
                load_account(&store, operation.account_id).map_err(|_| "OUTBOX_ACCOUNT_MISSING")?;
            let mapping = store
                .imap_uid_by_message_id(message_id)
                .map_err(|_| "OUTBOX_IMAP_UID_LOOKUP_FAILED")?
                .filter(|mapping| mapping.account_id == operation.account_id)
                .ok_or("OUTBOX_IMAP_UID_UNAVAILABLE")?;
            let folder = store
                .folder_by_id(mapping.folder_id)
                .map_err(|_| "OUTBOX_IMAP_FOLDER_MISSING")?;
            let server = load_or_infer_server_config(&store, &account)
                .map_err(|_| "OUTBOX_SERVER_CONFIG")?;
            let credentials = resolve_imap_credentials_fresh(operation.account_id, &account)
                .map_err(|_| "OUTBOX_CREDENTIALS")?;
            let client = build_imap_client(operation.account_id, &server, &store)
                .map_err(|_| "OUTBOX_IMAP_CLIENT")?;
            let username = login_username(&account, &server);
            (mapping, folder, client, username, credentials)
        };
        let flags = client
            .fetch_verified_uid_flags(
                &username,
                &credentials.secret,
                &folder.path,
                mapping.uid,
                mapping.uid_validity,
                credentials.secret_kind,
            )
            .await
            .map_err(|_| "OUTBOX_IMAP_FLAGS_FETCH_FAILED")?
            .ok_or("OUTBOX_IMAP_COORDINATES_UNVERIFIED")?;
        let store = self.store.lock().map_err(|_| "OUTBOX_STORE_LOCK")?;
        let same_mapping = store
            .imap_uid_by_message_id(message_id)
            .ok()
            .flatten()
            .as_ref()
            == Some(&mapping);
        let same_folder = store
            .folder_by_id(mapping.folder_id)
            .is_ok_and(|current| current.path == folder.path);
        if !same_mapping || !same_folder {
            return Err("OUTBOX_IMAP_COORDINATES_CHANGED");
        }
        if patch.seen.is_none_or(|expected| flags.seen == expected)
            && patch
                .flagged
                .is_none_or(|expected| flags.flagged == expected)
        {
            Ok(OutboxReconciliationResult::KnownDone)
        } else {
            // 旗标也可能被其他设备改过，不推断原操作从未发生。
            Err("OUTBOX_IMAP_FLAGS_MISMATCH")
        }
    }

    pub(crate) fn account_protocol(&self, account_id: Uuid) -> Option<ProtocolKind> {
        let guard = self.store.lock().ok()?;
        load_account(&guard, account_id)
            .ok()
            .map(|account| account.protocol)
    }

    pub(crate) fn policy_blocks_write(&self, email: &str) -> bool {
        self.config
            .account_policies
            .iter()
            .find(|(policy_email, _)| policy_email.eq_ignore_ascii_case(email))
            .is_some_and(|(_, policy)| policy.read_only && !policy.allow_write_tests)
    }
}
