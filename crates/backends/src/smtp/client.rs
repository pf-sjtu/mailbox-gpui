use super::*;

impl SmtpClient {
    /// 创建 SMTP 客户端（无代理）。
    #[must_use]
    pub const fn new(config: SmtpConnectionConfig) -> Self {
        Self {
            config,
            proxy: None,
        }
    }

    /// 创建带显式代理隧道的 SMTP 客户端。
    #[must_use]
    pub const fn with_proxy(
        config: SmtpConnectionConfig,
        proxy: crate::proxy_tunnel::ProxyTunnelTarget,
    ) -> Self {
        Self {
            config,
            proxy: Some(proxy),
        }
    }

    /// 按可选 `AccountProxyConfig` 构造 SMTP 客户端（空 host 自动回退直连）。
    #[must_use]
    pub fn with_account_proxy(
        config: SmtpConnectionConfig,
        proxy: Option<&mailbox_core::AccountProxyConfig>,
        password: Option<String>,
    ) -> Self {
        Self {
            config,
            proxy: proxy.and_then(|cfg| {
                crate::proxy_tunnel::ProxyTunnelTarget::from_account_proxy(cfg, password)
            }),
        }
    }

    /// 发送邮件。
    ///
    /// # Errors
    ///
    /// 当草稿非法、MIME 构建失败、连接/鉴权失败或服务端拒绝时返回错误。
    pub fn send_message(&self, auth: &SmtpAuth<'_>, draft: &OutboundMessage) -> AppResult<String> {
        self.send_message_with_id(auth, draft, &generate_rfc822_message_id())
    }

    /// 使用调用方提供的 RFC 5322 `Message-ID` 发送，便于超时后重试时保持同一 ident。
    ///
    /// # Errors
    ///
    /// 当草稿非法、MIME 构建失败、连接/鉴权失败或服务端拒绝时返回错误。
    pub fn send_message_with_id(
        &self,
        auth: &SmtpAuth<'_>,
        draft: &OutboundMessage,
        message_id: &str,
    ) -> AppResult<String> {
        let timer = mailbox_core::Timer::start();
        let raw = build_mime_message_with_id(draft, message_id)?;
        let envelope = smtp_envelope(draft)?;
        let credentials = Credentials::new(auth.username.to_owned(), auth.secret.to_owned());
        let mailer = smtp_transport(&self.config, self.proxy.as_ref(), credentials, None)?;
        let result = mailer
            .send_raw(&envelope, &raw)
            .map_err(|error| smtp_send_error(&error));
        let success = result.is_ok();
        timer.record("smtp.send", success);
        result?;
        Ok(message_id.to_owned())
    }

    /// 用 `OAuth2` access token 经 SMTP `AUTH XOAUTH2` 发送（Gmail / Outlook `M365`）。
    ///
    /// `username` 为发件邮箱，`access_token` 为有效 `OAuth2` token，调用方负责刷新。
    ///
    /// # Errors
    ///
    /// 当草稿非法、MIME 构建失败、连接/鉴权失败或服务端拒绝时返回错误。
    pub fn send_message_xoauth2(
        &self,
        username: &str,
        access_token: &str,
        draft: &OutboundMessage,
    ) -> AppResult<String> {
        self.send_message_xoauth2_with_id(
            username,
            access_token,
            draft,
            &generate_rfc822_message_id(),
        )
    }

    /// 使用调用方提供的 RFC 5322 `Message-ID` 经 `AUTH XOAUTH2` 发送。
    ///
    /// # Errors
    ///
    /// 当草稿非法、MIME 构建失败、连接/鉴权失败或服务端拒绝时返回错误。
    pub fn send_message_xoauth2_with_id(
        &self,
        username: &str,
        access_token: &str,
        draft: &OutboundMessage,
        message_id: &str,
    ) -> AppResult<String> {
        let timer = mailbox_core::Timer::start();
        let raw = build_mime_message_with_id(draft, message_id)?;
        let envelope = smtp_envelope(draft)?;
        let credentials = Credentials::new(username.to_owned(), access_token.to_owned());
        let mailer = smtp_transport(
            &self.config,
            self.proxy.as_ref(),
            credentials,
            Some(lettre::transport::smtp::authentication::Mechanism::Xoauth2),
        )?;
        let result = mailer
            .send_raw(&envelope, &raw)
            .map_err(|error| smtp_send_error(&error));
        let success = result.is_ok();
        timer.record("smtp.send", success);
        result?;
        Ok(message_id.to_owned())
    }
}

impl SmtpBackend {
    /// 创建 SMTP `MailBackend`。
    #[must_use]
    pub const fn new(client: SmtpClient, auth: SmtpBackendAuth) -> Self {
        Self { client, auth }
    }
}

#[async_trait]
impl MailBackend for SmtpBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            protocol: ProtocolKind::ImapSmtp,
            features: BackendFeatureSet {
                folders: FolderCapability::None,
                flags: FlagCapability::LocalOnly,
                move_messages: MoveCapability::None,
                push: PushCapability::Poll,
                send: SendCapability::Smtp,
            },
        }
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        Err(unsupported_smtp_operation("SMTP_LIST_FOLDERS_UNSUPPORTED"))
    }

    async fn fetch_envelopes(
        &self,
        _folder_id: FolderId,
        _page: u32,
        _page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        Err(unsupported_smtp_operation(
            "SMTP_FETCH_ENVELOPES_UNSUPPORTED",
        ))
    }

    async fn fetch_message_body(&self, _message_id: MessageId) -> AppResult<Vec<u8>> {
        Err(unsupported_smtp_operation("SMTP_FETCH_BODY_UNSUPPORTED"))
    }

    async fn set_flags(&self, _message_id: MessageId, _patch: FlagPatch) -> AppResult<()> {
        Err(unsupported_smtp_operation("SMTP_SET_FLAGS_UNSUPPORTED"))
    }

    async fn append_message(
        &self,
        _folder_id: FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Err(unsupported_smtp_operation("SMTP_APPEND_UNSUPPORTED"))
    }

    async fn move_message(
        &self,
        _message_id: MessageId,
        _target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt> {
        Err(unsupported_smtp_operation("SMTP_MOVE_UNSUPPORTED"))
    }

    async fn send_message(&self, draft: OutboundMessage) -> AppResult<SendReceipt> {
        let auth = SmtpAuth {
            username: &self.auth.username,
            secret: &self.auth.secret,
        };
        Ok(SendReceipt {
            message_id: self.client.send_message(&auth, &draft)?,
        })
    }
}

pub(crate) fn smtp_transport(
    config: &SmtpConnectionConfig,
    proxy: Option<&crate::proxy_tunnel::ProxyTunnelTarget>,
    credentials: Credentials,
    mechanism: Option<lettre::transport::smtp::authentication::Mechanism>,
) -> AppResult<SmtpTransport> {
    if config.host.trim().is_empty() {
        return Err(AppError::validation(
            "SMTP_HOST_EMPTY",
            "smtp host must not be empty",
        ));
    }
    let builder = if let Some(target) = proxy {
        let local_port = spawn_smtp_proxy_bridge(config, target)?;
        let tls = smtp_tls_mode(config)?;
        SmtpTransport::builder_dangerous("127.0.0.1")
            .port(local_port)
            .tls(tls)
    } else {
        let base = match config.security {
            SocketSecurity::Ssl => SmtpTransport::relay(&config.host),
            SocketSecurity::Starttls => SmtpTransport::starttls_relay(&config.host),
        }
        .map_err(|error| smtp_setup_error(&error))?
        .port(config.port);
        sandbox_relay_tls(base, config)?
    }
    .credentials(credentials)
    .timeout(Some(config.timeout));
    let builder = match mechanism {
        Some(mechanism) => builder.authentication(vec![mechanism]),
        None => builder,
    };
    Ok(builder.build())
}

fn smtp_bridge_error(message: String) -> AppError {
    AppError::Network {
        code: "SMTP_PROXY_BRIDGE_FAILED".to_owned(),
        message,
        retryable: true,
    }
}

fn smtp_tls_mode(config: &SmtpConnectionConfig) -> AppResult<lettre::transport::smtp::client::Tls> {
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    let builder = TlsParameters::builder(config.host.clone());
    #[cfg(feature = "insecure-tls-sandbox")]
    let builder = builder
        .dangerous_accept_invalid_certs(true)
        .dangerous_accept_invalid_hostnames(true);
    let parameters = builder.build().map_err(|error| smtp_setup_error(&error))?;
    Ok(match config.security {
        SocketSecurity::Ssl => Tls::Wrapper(parameters),
        SocketSecurity::Starttls => Tls::Required(parameters),
    })
}

fn spawn_smtp_proxy_bridge(
    config: &SmtpConnectionConfig,
    proxy: &crate::proxy_tunnel::ProxyTunnelTarget,
) -> AppResult<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|error| smtp_bridge_error(error.to_string()))?;
    let local_port = listener
        .local_addr()
        .map_err(|error| smtp_bridge_error(error.to_string()))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|error| smtp_bridge_error(error.to_string()))?;
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<AppResult<()>>(1);
    let host = config.host.clone();
    let port = config.port;
    let timeout = config.timeout;
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(error) => {
                let _ = ready_tx.send(Err(smtp_bridge_error(error.to_string())));
                return;
            }
        };
        runtime.block_on(async move {
            let mut remote =
                match crate::proxy_tunnel::connect_target(&host, port, Some(&proxy), timeout).await
                {
                    Ok(stream) => {
                        let _ = ready_tx.send(Ok(()));
                        stream
                    }
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };
            let Ok(tokio_listener) = tokio::net::TcpListener::from_std(listener) else {
                return;
            };
            if let Ok(Ok((mut local, _))) =
                tokio::time::timeout(timeout, tokio_listener.accept()).await
            {
                let _ = tokio::io::copy_bidirectional(&mut local, &mut remote).await;
            }
        });
    });
    ready_rx
        .recv()
        .map_err(|error| smtp_bridge_error(error.to_string()))??;
    Ok(local_port)
}

/// 默认保持系统根证书校验，不改动 TLS。
///
/// 仅当显式启用 `insecure-tls-sandbox` feature（真实协议沙箱测试，对接 GreenMail/Stalwart
/// 自签证书）时，替换为接受无效证书与主机名的 TLS 参数。该 feature 默认关闭，绝不进入
/// release/生产构建。
#[cfg_attr(
    not(feature = "insecure-tls-sandbox"),
    allow(clippy::unnecessary_wraps, reason = "feature 关闭时保持签名一致")
)]
pub(crate) fn sandbox_relay_tls(
    builder: lettre::transport::smtp::SmtpTransportBuilder,
    config: &SmtpConnectionConfig,
) -> AppResult<lettre::transport::smtp::SmtpTransportBuilder> {
    #[cfg(feature = "insecure-tls-sandbox")]
    {
        use lettre::transport::smtp::client::{Tls, TlsParameters};
        let parameters = TlsParameters::builder(config.host.clone())
            .dangerous_accept_invalid_certs(true)
            .dangerous_accept_invalid_hostnames(true)
            .build()
            .map_err(|error| smtp_setup_error(&error))?;
        let tls = match config.security {
            SocketSecurity::Ssl => Tls::Wrapper(parameters),
            SocketSecurity::Starttls => Tls::Required(parameters),
        };
        Ok(builder.tls(tls))
    }
    #[cfg(not(feature = "insecure-tls-sandbox"))]
    {
        let _ = config;
        Ok(builder)
    }
}

pub(crate) fn smtp_envelope(draft: &OutboundMessage) -> AppResult<Envelope> {
    validate_outbound_message(draft)?;
    let recipients = draft
        .to
        .iter()
        .chain(draft.cc.iter())
        .chain(draft.bcc.iter())
        .map(|address| parse_address(&address.address))
        .collect::<AppResult<Vec<_>>>()?;
    Envelope::new(Some(parse_address(&draft.from.address)?), recipients).map_err(
        |error: LettreError| AppError::validation("SMTP_ENVELOPE_INVALID", error.to_string()),
    )
}

/// 校验 SMTP 发件人与各收件人地址，避免在预检阶段构建整份 MIME。
///
/// # Errors
///
/// 地址、邮件内容或收件人列表不符合发送约束时返回错误。
pub fn validate_smtp_envelope(draft: &OutboundMessage) -> AppResult<()> {
    smtp_envelope(draft).map(|_| ())
}
