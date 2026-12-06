use super::*;

/// POP3 `MailBackend` 实现。
///
/// POP3 只提供单收件箱读信模型；发送由 SMTP 后端单独承担。
#[derive(Debug, Clone)]
pub struct Pop3Backend {
    pub(crate) client: Pop3Client,
    pub(crate) auth: Pop3BackendAuth,
    pub(crate) inbox_id: FolderId,
}

impl Pop3Backend {
    /// 创建 POP3 `MailBackend`。
    #[must_use]
    pub fn new(client: Pop3Client, auth: Pop3BackendAuth) -> Self {
        let account_id = client.config.account_id;
        Self {
            client,
            auth,
            inbox_id: pop3_inbox_id(account_id),
        }
    }

    pub(crate) fn auth(&self) -> Pop3Auth<'_> {
        Pop3Auth {
            username: &self.auth.username,
            secret: &self.auth.secret,
        }
    }

    /// 一次性拉取 POP3 收件箱描述与最新分页信封。
    ///
    /// # Errors
    ///
    /// 当连接、登录、列举收件箱或解析信封失败时返回错误。
    pub async fn fetch_inbox_snapshot(
        config: Pop3ConnectionConfig,
        proxy: Option<ProxyTunnelTarget>,
        username: String,
        secret: String,
        page_size: u32,
    ) -> AppResult<(Folder, Vec<MessageEnvelope>)> {
        let client = proxy.map_or_else(
            || Pop3Client::new(config.clone()),
            |target| Pop3Client::with_proxy(config.clone(), target),
        );
        let backend = Self::new(client, Pop3BackendAuth { username, secret });
        let inbox = backend
            .list_folders()
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| AppError::NotFound {
                code: "POP3_INBOX_MISSING".to_owned(),
                message: "POP3 backend did not expose an inbox folder".to_owned(),
            })?;
        let envelopes = backend.fetch_envelopes(inbox.id, 0, page_size).await?;
        Ok((inbox, envelopes))
    }
}

#[async_trait]
impl MailBackend for Pop3Backend {
    fn capabilities(&self) -> BackendCapabilities {
        pop3_capabilities()
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        Ok(vec![pop3_inbox_folder(
            self.client.config.account_id,
            self.inbox_id,
        )])
    }

    async fn fetch_envelopes(
        &self,
        folder_id: FolderId,
        page: u32,
        page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        validate_pop3_folder(folder_id, self.inbox_id)?;
        if page_size == 0 {
            return Ok(Vec::new());
        }
        let mut session = self.client.login(&self.auth()).await?;
        let uidls = session.command_multiline("UIDL").await?;
        let start = usize::try_from(page)
            .ok()
            .and_then(|value| value.checked_mul(usize::try_from(page_size).ok()?))
            .ok_or_else(|| AppError::validation("POP3_PAGE_OVERFLOW", "pop3 page overflow"))?;
        let limit = usize::try_from(page_size)
            .map_err(|_| AppError::validation("POP3_PAGE_SIZE_INVALID", "page size too large"))?;
        let mut newest_first = parse_uidl_lines(&uidls)?;
        newest_first.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
        let selected = newest_first.into_iter().skip(start).take(limit);
        let mut envelopes = Vec::new();
        for (number, uidl) in selected {
            let raw = match session.command_multiline(&format!("TOP {number} 0")).await {
                Ok(headers) => headers.join("\r\n"),
                Err(AppError::Auth { code, .. }) if code == "POP3_COMMAND_FAILED" => {
                    String::from_utf8_lossy(&session.retrieve_rfc822(number).await?).into_owned()
                }
                Err(error) => return Err(error),
            };
            envelopes.push(pop3_envelope_from_raw(
                self.client.config.account_id,
                self.inbox_id,
                &uidl,
                &raw,
            ));
        }
        session.quit().await;
        Ok(envelopes)
    }

    async fn fetch_message_body(&self, message_id: MessageId) -> AppResult<Vec<u8>> {
        let mut session = self.client.login(&self.auth()).await?;
        let uidls = session.command_multiline("UIDL").await?;
        // POP3 序号只在当前事务内稳定。UIDL 查找和 RETR 必须共用该事务。
        let result = if let Some((number, _)) =
            parse_uidl_lines(&uidls)?.into_iter().find(|(_, uidl)| {
                pop3_message_id(self.client.config.account_id, self.inbox_id, uidl) == message_id
            }) {
            session.retrieve_rfc822(number).await
        } else {
            Err(AppError::NotFound {
                code: "POP3_MESSAGE_NOT_FOUND".to_owned(),
                message: "pop3 message was not found by UIDL".to_owned(),
            })
        };
        if result.is_ok() {
            session.quit().await;
        }
        result
    }

    async fn set_flags(&self, _message_id: MessageId, _patch: FlagPatch) -> AppResult<()> {
        Err(unsupported_pop3_operation("POP3_SET_FLAGS_UNSUPPORTED"))
    }

    async fn append_message(
        &self,
        _folder_id: FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Err(unsupported_pop3_operation("POP3_APPEND_UNSUPPORTED"))
    }

    async fn move_message(
        &self,
        _message_id: MessageId,
        _target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt> {
        Err(unsupported_pop3_operation("POP3_MOVE_UNSUPPORTED"))
    }

    async fn send_message(&self, _draft: OutboundMessage) -> AppResult<SendReceipt> {
        Err(unsupported_pop3_operation("POP3_SEND_UNSUPPORTED"))
    }
}

/// 返回 POP3 后端能力描述。
#[must_use]
pub const fn pop3_capabilities() -> BackendCapabilities {
    BackendCapabilities {
        protocol: ProtocolKind::Pop3Smtp,
        features: BackendFeatureSet {
            folders: FolderCapability::None,
            flags: FlagCapability::LocalOnly,
            move_messages: MoveCapability::None,
            push: PushCapability::Poll,
            send: SendCapability::None,
        },
    }
}
