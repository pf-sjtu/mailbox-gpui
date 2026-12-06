use super::*;

/// JMAP `MailBackend` 实现。
#[derive(Debug, Clone)]
pub struct JmapBackend {
    pub(crate) client: JmapClient,
    pub(crate) auth: JmapBackendAuth,
}

impl JmapBackend {
    /// 创建 JMAP `MailBackend`。
    #[must_use]
    pub const fn new(client: JmapClient, auth: JmapBackendAuth) -> Self {
        Self { client, auth }
    }

    pub(crate) fn auth(&self) -> JmapAuth<'_> {
        JmapAuth {
            access_token: &self.auth.access_token,
        }
    }
}

#[async_trait]
impl MailBackend for JmapBackend {
    fn capabilities(&self) -> BackendCapabilities {
        jmap_capabilities()
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        let mailboxes = self.client.list_mailboxes(&self.auth()).await?;
        Ok(mailboxes
            .into_iter()
            .map(|mailbox| jmap_mailbox_to_folder(self.client.config.account_id, &mailbox))
            .collect())
    }

    async fn fetch_envelopes(
        &self,
        folder_id: FolderId,
        page: u32,
        page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if page_size == 0 {
            return Ok(Vec::new());
        }
        let mailboxes = self.client.list_mailboxes(&self.auth()).await?;
        let mailbox = mailboxes
            .iter()
            .find(|mailbox| jmap_folder_id(self.client.config.account_id, &mailbox.id) == folder_id)
            .ok_or_else(|| AppError::NotFound {
                code: "JMAP_MAILBOX_NOT_FOUND".to_owned(),
                message: "jmap mailbox was not found".to_owned(),
            })?;
        let position = page
            .checked_mul(page_size)
            .ok_or_else(|| AppError::validation("JMAP_PAGE_OVERFLOW", "jmap page overflow"))?;
        let ids = self
            .client
            .query_email_ids(&self.auth(), &mailbox.id, position, page_size)
            .await?;
        let emails = self.client.get_emails(&self.auth(), &ids).await?;
        Ok(emails
            .into_iter()
            .map(|email| jmap_email_to_envelope(self.client.config.account_id, folder_id, &email))
            .collect())
    }

    async fn fetch_message_body(&self, _message_id: MessageId) -> AppResult<Vec<u8>> {
        Err(unsupported_jmap_operation(
            "JMAP_FETCH_BODY_REQUIRES_BLOB_DOWNLOAD",
        ))
    }

    async fn set_flags(&self, _message_id: MessageId, _patch: FlagPatch) -> AppResult<()> {
        Err(unsupported_jmap_operation("JMAP_SET_FLAGS_NOT_WIRED"))
    }

    async fn append_message(
        &self,
        _folder_id: FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Err(unsupported_jmap_operation("JMAP_APPEND_NOT_WIRED"))
    }

    async fn move_message(
        &self,
        _message_id: MessageId,
        _target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt> {
        Err(unsupported_jmap_operation("JMAP_MOVE_NOT_WIRED"))
    }

    async fn send_message(&self, _draft: OutboundMessage) -> AppResult<SendReceipt> {
        Err(unsupported_jmap_operation("JMAP_SEND_NOT_WIRED"))
    }
}

/// 返回 JMAP 后端能力描述。
#[must_use]
pub const fn jmap_capabilities() -> BackendCapabilities {
    BackendCapabilities {
        protocol: ProtocolKind::Jmap,
        features: BackendFeatureSet {
            folders: FolderCapability::Server,
            flags: FlagCapability::LocalOnly,
            move_messages: MoveCapability::None,
            push: PushCapability::Poll,
            send: SendCapability::None,
        },
    }
}
