use super::*;

/// 把 JMAP 低层读模型适配为基于本地缓存的 `MailBackend`。
///
/// 信封与文件夹来自本地 store；正文/标志/移动/发送在读模型 MVP 阶段未接线。
pub struct JmapMailboxBackend {
    pub(crate) account_id: AccountId,
    pub(crate) store: Arc<Mutex<MailboxStore>>,
}

impl JmapMailboxBackend {
    /// 创建 JMAP 缓存读后端。
    #[must_use]
    pub const fn new(account_id: AccountId, store: Arc<Mutex<MailboxStore>>) -> Self {
        Self { account_id, store }
    }
}

#[async_trait]
impl MailBackend for JmapMailboxBackend {
    fn capabilities(&self) -> BackendCapabilities {
        jmap_capabilities()
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        lock_store(&self.store)?.list_folders(self.account_id)
    }

    async fn fetch_envelopes(
        &self,
        folder_id: FolderId,
        page: u32,
        page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        let offset = page_offset(page, page_size)?;
        lock_store(&self.store)?.list_message_envelopes_by_folder(folder_id, page_size, offset)
    }

    async fn fetch_message_body(&self, _message_id: MessageId) -> AppResult<Vec<u8>> {
        Err(not_wired("JMAP_FETCH_BODY_REQUIRES_BLOB_DOWNLOAD"))
    }

    async fn set_flags(&self, _message_id: MessageId, _patch: FlagPatch) -> AppResult<()> {
        Err(not_wired("JMAP_SET_FLAGS_NOT_WIRED"))
    }

    async fn append_message(
        &self,
        _folder_id: FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Err(not_wired("JMAP_APPEND_NOT_WIRED"))
    }

    async fn move_message(
        &self,
        _message_id: MessageId,
        _target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt> {
        Err(not_wired("JMAP_MOVE_NOT_WIRED"))
    }

    async fn send_message(&self, _draft: OutboundMessage) -> AppResult<SendReceipt> {
        Err(not_wired("JMAP_SEND_NOT_WIRED"))
    }
}

pub(crate) fn pending_state(account_id: AccountId) -> JmapAccountState {
    JmapAccountState {
        account_id,
        mailbox_state: None,
        email_state: None,
        error_json: None,
    }
}

pub(crate) fn jmap_rows_for_refresh(
    store: &MailboxStore,
    account_id: AccountId,
    folder_id: FolderId,
    emails: Vec<JmapEmail>,
) -> AppResult<(Vec<(MessageEnvelope, JmapMessageMapping)>, usize)> {
    let mut rows = Vec::new();
    let mut skipped_existing = 0;
    for email in emails {
        let folder_id = if let Some(id) = store.message_id_by_jmap_email(account_id, &email.id)? {
            skipped_existing += 1;
            store.message_envelope(id)?.folder_id
        } else {
            folder_id
        };
        let envelope = jmap_email_to_envelope(account_id, folder_id, &email);
        let mapping = JmapMessageMapping {
            account_id,
            folder_id,
            message_id: envelope.id,
            email_id: email.id,
        };
        rows.push((envelope, mapping));
    }
    Ok((rows, skipped_existing))
}

pub(crate) fn lock_store(store: &Mutex<MailboxStore>) -> AppResult<MutexGuard<'_, MailboxStore>> {
    store.lock().map_err(|error| AppError::Internal {
        code: "MAILBOX_STORE_LOCK_POISONED".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn page_offset(page: u32, page_size: u32) -> AppResult<u32> {
    page.checked_mul(page_size)
        .ok_or_else(|| AppError::validation("PAGE_OFFSET_OVERFLOW", "page offset overflow"))
}

pub(crate) fn not_wired(code: &str) -> AppError {
    AppError::validation(
        code,
        "operation is not wired by the current JMAP read-model stage",
    )
}
