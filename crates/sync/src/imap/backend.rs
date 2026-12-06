use super::*;

mod bodies;
use bodies::{body_mapping_changed, uid_mapping_is_current};

/// IMAP `MailBackend` 适配器所需的 UID 级网络源。
#[async_trait]
pub trait ImapBackendSource: Send + Sync {
    /// 核对 `UIDVALIDITY` 后，按 mailbox + UID 拉取原始 RFC 822 邮件。
    async fn fetch_message_body(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
        uid: u32,
        expected_uid_validity: u64,
    ) -> AppResult<Vec<u8>>;

    /// 按 mailbox + UID 设置或移除 IMAP flag。
    async fn set_flag(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
        uid: u32,
        flag: &str,
        enabled: bool,
        expected_uid_validity: u64,
    ) -> AppResult<()>;

    /// 按源 mailbox + UID 将消息移动到目标 mailbox。
    async fn move_uid_message(
        &self,
        auth: &ImapBackendAuth,
        source_mailbox: &str,
        uid: u32,
        target_mailbox: &str,
    ) -> AppResult<ImapMoveOutcome>;

    /// 一次会话批量拉取「仅文本正文」（AI 分级用）。
    ///
    /// 默认实现返回不支持错误，测试 fake 无需实现；生产 `AsyncImapClient` 覆盖。
    async fn fetch_text_bodies(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
        uids: &[u32],
        expected_uid_validity: u64,
    ) -> AppResult<Vec<ImapTextBodyFetch>> {
        let _ = (auth, mailbox, uids, expected_uid_validity);
        Err(AppError::validation(
            "IMAP_TEXT_FETCH_UNSUPPORTED",
            "fetch_text_bodies is not implemented by this IMAP source",
        ))
    }

    /// 一次会话拉取整个 mailbox 的信封（`UID FETCH 1:*`，缺日期远端回填用）。
    ///
    /// 默认实现返回不支持错误；生产 `AsyncImapClient` 覆盖。
    async fn fetch_all_envelopes(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
    ) -> AppResult<Vec<ImapEnvelope>> {
        let _ = (auth, mailbox);
        Err(AppError::validation(
            "IMAP_ENVELOPE_SCAN_UNSUPPORTED",
            "fetch_all_envelopes is not implemented by this IMAP source",
        ))
    }
}

#[async_trait]
impl ImapBackendSource for AsyncImapClient {
    async fn fetch_message_body(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
        uid: u32,
        expected_uid_validity: u64,
    ) -> AppResult<Vec<u8>> {
        self.fetch_message_body_checked(
            &auth.username,
            &auth.secret,
            mailbox,
            uid,
            auth.secret_kind,
            expected_uid_validity,
        )
        .await
    }

    async fn set_flag(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
        uid: u32,
        flag: &str,
        enabled: bool,
        expected_uid_validity: u64,
    ) -> AppResult<()> {
        self.set_flag_checked(
            &auth.username,
            &auth.secret,
            mailbox,
            uid,
            flag,
            enabled,
            auth.secret_kind,
            expected_uid_validity,
        )
        .await
    }

    async fn move_uid_message(
        &self,
        auth: &ImapBackendAuth,
        source_mailbox: &str,
        uid: u32,
        target_mailbox: &str,
    ) -> AppResult<ImapMoveOutcome> {
        self.move_uid_message(
            &auth.username,
            &auth.secret,
            source_mailbox,
            uid,
            target_mailbox,
            auth.secret_kind,
        )
        .await
    }

    async fn fetch_text_bodies(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
        uids: &[u32],
        expected_uid_validity: u64,
    ) -> AppResult<Vec<ImapTextBodyFetch>> {
        self.fetch_message_text_bodies_checked(
            &auth.username,
            &auth.secret,
            mailbox,
            uids,
            auth.secret_kind,
            expected_uid_validity,
        )
        .await
    }

    async fn fetch_all_envelopes(
        &self,
        auth: &ImapBackendAuth,
        mailbox: &str,
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.fetch_all_envelopes(&auth.username, &auth.secret, mailbox, auth.secret_kind)
            .await
    }
}

/// 将低层 IMAP UID API 适配为本地 UUID 语义的 `MailBackend`。
///
/// 信封列表来自本地缓存；正文与标准 flag 写入通过 `imap_message_uids`
/// 映射定位远端 mailbox + UID 后执行。
pub struct ImapMailboxBackend {
    account_id: AccountId,
    pub(crate) store: Arc<Mutex<MailboxStore>>,
    source: Arc<dyn ImapBackendSource>,
    auth: ImapBackendAuth,
}

impl ImapMailboxBackend {
    /// 创建 IMAP `MailBackend` 适配器。
    #[must_use]
    pub fn new(
        account_id: AccountId,
        store: Arc<Mutex<MailboxStore>>,
        source: Arc<dyn ImapBackendSource>,
        auth: ImapBackendAuth,
    ) -> Self {
        Self {
            account_id,
            store,
            source,
            auth,
        }
    }

    /// 拉取整个文件夹的远端信封（缺日期回填的匹配源）。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在、账户不匹配或底层拉取失败时返回错误。
    pub async fn fetch_folder_envelopes(
        &self,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<Vec<ImapEnvelope>> {
        let path = {
            let store = lock_store(&self.store)?;
            let folder = store.folder_by_id(folder_id)?;
            ensure_account(self.account_id, folder.account_id)?;
            folder.path
        };
        self.source.fetch_all_envelopes(&self.auth, &path).await
    }
}

#[async_trait]
impl MailBackend for ImapMailboxBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            protocol: ProtocolKind::ImapSmtp,
            features: BackendFeatureSet {
                folders: FolderCapability::Server,
                flags: FlagCapability::Server,
                move_messages: MoveCapability::CopyExpunge,
                push: PushCapability::Poll,
                send: SendCapability::None,
            },
        }
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        lock_store(&self.store)?.list_folders(self.account_id)
    }

    async fn fetch_envelopes(
        &self,
        folder_id: mailbox_core::FolderId,
        page: u32,
        page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        let offset = page_offset(page, page_size)?;
        lock_store(&self.store)?.list_message_envelopes_by_folder(folder_id, page_size, offset)
    }

    async fn fetch_message_body(&self, message_id: MessageId) -> AppResult<Vec<u8>> {
        self.fetch_message_body_with_mapping(message_id)
            .await
            .map(|(body, _)| body)
    }

    async fn set_flags(&self, message_id: MessageId, patch: FlagPatch) -> AppResult<()> {
        let (mapping, mailbox) = {
            let store = lock_store(&self.store)?;
            self.message_uid_location(&store, message_id)?
        };
        if let Some(seen) = patch.seen {
            self.source
                .set_flag(
                    &self.auth,
                    &mailbox,
                    mapping.uid,
                    "\\Seen",
                    seen,
                    mapping.uid_validity,
                )
                .await?;
        }
        if let Some(flagged) = patch.flagged {
            self.source
                .set_flag(
                    &self.auth,
                    &mailbox,
                    mapping.uid,
                    "\\Flagged",
                    flagged,
                    mapping.uid_validity,
                )
                .await?;
        }
        for keyword in &patch.custom_keywords {
            self.source
                .set_flag(
                    &self.auth,
                    &mailbox,
                    mapping.uid,
                    keyword,
                    true,
                    mapping.uid_validity,
                )
                .await?;
        }
        for keyword in &patch.remove_custom_keywords {
            self.source
                .set_flag(
                    &self.auth,
                    &mailbox,
                    mapping.uid,
                    keyword,
                    false,
                    mapping.uid_validity,
                )
                .await?;
        }
        let store = lock_store(&self.store)?;
        if !uid_mapping_is_current(&store, &mapping, &mailbox)? {
            return Err(body_mapping_changed());
        }
        store.update_message_flags(message_id, patch.seen, patch.flagged)
    }

    async fn append_message(
        &self,
        folder_id: mailbox_core::FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Err(unsupported_backend_operation(
            "IMAP_APPEND_NOT_IMPLEMENTED",
            format!("append_message is not implemented for folder {folder_id}"),
        ))
    }

    async fn move_message(
        &self,
        message_id: MessageId,
        target_folder_id: mailbox_core::FolderId,
    ) -> AppResult<MoveReceipt> {
        let (mapping, source_folder, target_folder) = {
            let store = lock_store(&self.store)?;
            let mapping = required_imap_mapping(&store, message_id)?;
            let source_folder = store.folder_by_id(mapping.folder_id)?;
            let target_folder = store.folder_by_id(target_folder_id)?;
            ensure_account(self.account_id, mapping.account_id)?;
            ensure_account(self.account_id, source_folder.account_id)?;
            ensure_account(self.account_id, target_folder.account_id)?;
            (mapping, source_folder, target_folder)
        };
        let outcome = self
            .source
            .move_uid_message(
                &self.auth,
                &source_folder.path,
                mapping.uid,
                &target_folder.path,
            )
            .await?;
        super::move_commit::finalize_remote_move(
            &self.store,
            self.account_id,
            message_id,
            target_folder_id,
            &outcome,
        )?;
        Ok(MoveReceipt {
            message_id,
            target_folder_id,
            new_uid: outcome.new_uid,
        })
    }

    async fn send_message(&self, _draft: OutboundMessage) -> AppResult<SendReceipt> {
        Err(unsupported_backend_operation(
            "SMTP_SEND_NOT_IMPLEMENTED",
            "send_message is not implemented by the IMAP mailbox adapter",
        ))
    }
}
