use super::*;

/// Graph 邮件 `MailBackend` 适配器。OAuth access token 由调用方注入（不落库）。
///
/// `list_folders` 与 `send_message` 直接走 Graph REST；`fetch_envelopes`/`fetch_body`/
/// `set_flags`/`move_message` 需要本地 `FolderId`/`MessageId` → Graph remote id 映射（与
/// `jmap_message_ids` 同构），该映射存储接入后启用，当前返回结构化 `requires id map` 错误。
pub struct GraphMailBackend {
    pub(crate) client: GraphClient,
    pub(crate) access_token: String,
}

impl GraphMailBackend {
    /// 创建 Graph `MailBackend`。
    #[must_use]
    pub fn new(client: GraphClient, access_token: String) -> Self {
        Self {
            client,
            access_token,
        }
    }

    pub(crate) fn auth(&self) -> GraphAuth<'_> {
        GraphAuth {
            access_token: &self.access_token,
        }
    }
}

#[async_trait::async_trait]
impl crate::MailBackend for GraphMailBackend {
    fn capabilities(&self) -> crate::BackendCapabilities {
        crate::BackendCapabilities {
            protocol: mailbox_core::ProtocolKind::Exchange,
            features: crate::BackendFeatureSet {
                folders: crate::FolderCapability::Server,
                flags: crate::FlagCapability::Server,
                move_messages: crate::MoveCapability::Native,
                push: crate::PushCapability::Poll,
                send: crate::SendCapability::Smtp,
            },
        }
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        self.client.list_folders(self.auth()).await
    }

    async fn fetch_envelopes(
        &self,
        _folder_id: FolderId,
        _page: u32,
        _page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        Err(graph_requires_id_map(
            "GRAPH_FETCH_ENVELOPES_REQUIRES_ID_MAP",
        ))
    }

    async fn fetch_message_body(&self, _message_id: MessageId) -> AppResult<Vec<u8>> {
        Err(graph_requires_id_map("GRAPH_FETCH_BODY_REQUIRES_ID_MAP"))
    }

    async fn set_flags(&self, _message_id: MessageId, _patch: crate::FlagPatch) -> AppResult<()> {
        Err(graph_requires_id_map("GRAPH_SET_FLAGS_REQUIRES_ID_MAP"))
    }

    async fn append_message(
        &self,
        _folder_id: FolderId,
        _message: crate::OutboundMessage,
    ) -> AppResult<crate::AppendReceipt> {
        Err(graph_requires_id_map("GRAPH_APPEND_REQUIRES_ID_MAP"))
    }

    async fn move_message(
        &self,
        _message_id: MessageId,
        _target_folder_id: FolderId,
    ) -> AppResult<crate::MoveReceipt> {
        Err(graph_requires_id_map("GRAPH_MOVE_REQUIRES_ID_MAP"))
    }

    async fn send_message(&self, draft: crate::OutboundMessage) -> AppResult<crate::SendReceipt> {
        let message = outbound_to_graph_message(&draft);
        self.client.send_mail(self.auth(), &message).await?;
        Ok(crate::SendReceipt {
            message_id: String::new(),
        })
    }
}
