use super::*;
use std::fmt::Debug;
use tokio::io::{AsyncRead, AsyncWrite};

/// 低层 `async-imap` 客户端。
#[derive(Debug, Clone)]
pub struct AsyncImapClient {
    pub(crate) config: ImapConnectionConfig,
    pub(crate) proxy: Option<crate::proxy_tunnel::ProxyTunnelTarget>,
}

impl AsyncImapClient {
    /// 创建 IMAP 客户端（无代理）。
    #[must_use]
    pub const fn new(config: ImapConnectionConfig) -> Self {
        Self {
            config,
            proxy: None,
        }
    }

    /// 创建带账户级代理隧道的 IMAP 客户端。
    #[must_use]
    pub const fn with_proxy(
        config: ImapConnectionConfig,
        proxy: crate::proxy_tunnel::ProxyTunnelTarget,
    ) -> Self {
        Self {
            config,
            proxy: Some(proxy),
        }
    }

    pub(crate) async fn login(
        &self,
        username: &str,
        secret: &str,
        kind: ImapAuthKind,
    ) -> AppResult<ImapSession> {
        self.login_with_transport(username, secret, kind, |stream| stream)
            .await
    }

    pub(super) async fn login_with_transport<T>(
        &self,
        username: &str,
        secret: &str,
        kind: ImapAuthKind,
        wrap: impl Fn(CompatTlsStream) -> T + Send + Sync,
    ) -> AppResult<async_imap::Session<T>>
    where
        T: AsyncRead + AsyncWrite + Debug + Unpin + Send,
    {
        match kind {
            ImapAuthKind::Password => {
                let client = self.connect_with(&wrap).await?;
                match tokio::time::timeout(IMAP_COMMAND_DEADLINE, client.login(username, secret))
                    .await
                {
                    Ok(result) => result.map_err(|(error, _client)| {
                        auth_error("IMAP_LOGIN_FAILED", error.to_string())
                    }),
                    Err(_) => Err(timeout_error(
                        "IMAP_LOGIN_TIMEOUT",
                        "LOGIN exceeded 30 seconds".to_owned(),
                    )),
                }
            }
            ImapAuthKind::OAuthAccessToken => {
                self.authenticate_xoauth2(username, secret, &wrap).await
            }
        }
    }

    /// 使用与同步相同的传输和代理配置验证密码。
    ///
    /// # Errors
    ///
    /// 连接、传输配置或鉴权失败时返回错误。
    pub async fn validate_password(&self, username: &str, secret: &str) -> AppResult<()> {
        let session = self.login(username, secret, ImapAuthKind::Password).await?;
        logout_quietly(session).await;
        Ok(())
    }

    /// 用 `OAuth2` access token 经 `AUTHENTICATE XOAUTH2` 登录（Gmail / Outlook `M365`）。
    ///
    /// `username` 为登录邮箱，`access_token` 为有效的 `OAuth2` token，调用方负责按需刷新。
    /// Outlook/Exchange 常间歇返回 `User is authenticated but not connected`（官方侧已知问题），
    /// 本方法会自动重连重试（ID 握手变体 + multi-step XOAUTH2）。
    ///
    /// # Errors
    ///
    /// 当连接、TLS 或 XOAUTH2 鉴权失败时返回错误。
    pub async fn login_xoauth2(&self, username: &str, access_token: &str) -> AppResult<()> {
        let session = self
            .login(username, access_token, ImapAuthKind::OAuthAccessToken)
            .await?;
        logout_quietly(session).await;
        Ok(())
    }

    async fn authenticate_xoauth2<T>(
        &self,
        username: &str,
        access_token: &str,
        wrap: &(impl Fn(CompatTlsStream) -> T + Sync),
    ) -> AppResult<async_imap::Session<T>>
    where
        T: AsyncRead + AsyncWrite + Debug + Unpin + Send,
    {
        // Outlook 间歇 `User is authenticated but not connected`：重连 multi-step 可恢复。
        const ATTEMPTS: u32 = 6;
        let mut last_error: Option<AppError> = None;
        for attempt in 0..ATTEMPTS {
            match self
                .authenticate_xoauth2_once(username, access_token, attempt, wrap)
                .await
            {
                Ok(session) => return Ok(session),
                Err(error) => {
                    let retryable = is_outlook_xoauth2_retryable(&error);
                    last_error = Some(error);
                    if !retryable || attempt + 1 == ATTEMPTS {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(350 + u64::from(attempt) * 400)).await;
                }
            }
        }
        let error = last_error.unwrap_or_else(|| {
            auth_error(
                "IMAP_XOAUTH2_FAILED",
                "OAuth IMAP authentication failed after retries".to_owned(),
            )
        });
        Err(enrich_outlook_xoauth2_error(error))
    }

    async fn authenticate_xoauth2_once<T>(
        &self,
        username: &str,
        access_token: &str,
        attempt: u32,
        wrap: &(impl Fn(CompatTlsStream) -> T + Sync),
    ) -> AppResult<async_imap::Session<T>>
    where
        T: AsyncRead + AsyncWrite + Debug + Unpin + Send,
    {
        let mut client = self.connect_with(wrap).await?;
        // 奇数次仿 Thunderbird 发 ID，部分 Exchange 节点更稳
        if attempt % 2 == 1 {
            let _ = client
                .run_command_and_check_ok(
                    r#"ID ("name" "Thunderbird" "version" "115.0" "vendor" "Mozilla")"#,
                    None,
                )
                .await;
        }
        // process() 仅首次挑战返回载荷；失败 JSON 续谈时必须回空串。
        let authenticator = Xoauth2Authenticator {
            initial_response: Some(mailbox_core::xoauth2_initial_response(
                username,
                access_token,
            )),
        };
        match tokio::time::timeout(
            IMAP_COMMAND_DEADLINE,
            client.authenticate("XOAUTH2", authenticator),
        )
        .await
        {
            Ok(result) => result
                .map_err(|(error, _client)| auth_error("IMAP_XOAUTH2_FAILED", error.to_string())),
            Err(_) => Err(timeout_error(
                "IMAP_XOAUTH2_TIMEOUT",
                "AUTHENTICATE XOAUTH2 exceeded 30 seconds".to_owned(),
            )),
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "直连、SOCKS 隧道和三种 TLS 策略必须在同一连接工厂集中维护，拆分会重复安全分支"
    )]
    async fn connect_with<T>(
        &self,
        wrap: impl FnOnce(CompatTlsStream) -> T + Send,
    ) -> AppResult<async_imap::Client<T>>
    where
        T: AsyncRead + AsyncWrite + Debug + Unpin + Send,
    {
        let timer = mailbox_core::Timer::start();
        if self.config.host.trim().is_empty() {
            let _ = timer.record("imap.connect", false);
            return Err(AppError::validation(
                "IMAP_HOST_EMPTY",
                "imap host must not be empty",
            ));
        }
        // 系统 TLS 优先；仅握手类失败再换 OpenSSL 重连一次（老网关只认 PKCS#1 签名）。
        let mut last_error: Option<AppError> = None;
        for backend in TLS_BACKENDS {
            match self.establish(backend).await {
                Ok(tls) => {
                    let mut client = async_imap::Client::new(wrap(tls));
                    // 隐式 TLS 与 STARTTLS 升级后都必须先消费服务端 greeting，
                    // 否则后续 AUTHENTICATE/LOGIN 的首包解析错位（Outlook XOAUTH2 → connection lost）。
                    tokio::time::timeout(IMAP_COMMAND_DEADLINE, client.read_response())
                        .await
                        .map_err(|error| {
                            let _ = timer.record("imap.connect", false);
                            timeout_error("IMAP_GREETING_TIMEOUT", error.to_string())
                        })?
                        .map_err(|error| {
                            let _ = timer.record("imap.connect", false);
                            network_error("IMAP_GREETING_READ_FAILED", error.to_string(), true)
                        })?
                        .ok_or_else(|| {
                            let _ = timer.record("imap.connect", false);
                            network_error(
                                "IMAP_GREETING_MISSING",
                                "server closed connection before greeting".to_owned(),
                                true,
                            )
                        })?;
                    let _ = timer.record("imap.connect", true);
                    return Ok(client);
                }
                Err(error) => {
                    let retry = should_retry_with_openssl(backend, &error);
                    eprintln!("[imap] tls backend {backend:?} failed: {error}");
                    last_error = Some(error);
                    if !retry {
                        break;
                    }
                }
            }
        }
        let _ = timer.record("imap.connect", false);
        Err(last_error.unwrap_or_else(|| {
            network_error(
                "IMAP_TLS_FAILED",
                "imap tls backends exhausted".to_owned(),
                true,
            )
        }))
    }

    /// 建立一次完整传输：TCP → 可选 STARTTLS → TLS 握手。
    async fn establish(&self, backend: TlsBackend) -> AppResult<CompatTlsStream> {
        let tcp = crate::proxy_tunnel::connect_target(
            &self.config.host,
            self.config.port,
            self.proxy.as_ref(),
            self.config.timeout,
        )
        .await?;
        configure_imap_keepalive(&tcp);
        match self.config.security {
            SocketSecurity::Ssl => self.tls_handshake(backend, tcp).await,
            SocketSecurity::Starttls => {
                let mut client = async_imap::Client::new(tcp);
                tokio::time::timeout(IMAP_COMMAND_DEADLINE, client.read_response())
                    .await
                    .map_err(|error| timeout_error("IMAP_GREETING_TIMEOUT", error.to_string()))?
                    .map_err(|error| {
                        network_error("IMAP_GREETING_READ_FAILED", error.to_string(), true)
                    })?
                    .ok_or_else(|| {
                        network_error(
                            "IMAP_GREETING_MISSING",
                            "server closed connection before greeting".to_owned(),
                            true,
                        )
                    })?;
                tokio::time::timeout(
                    IMAP_COMMAND_DEADLINE,
                    client.run_command_and_check_ok("STARTTLS", None),
                )
                .await
                .map_err(|error| timeout_error("IMAP_STARTTLS_TIMEOUT", error.to_string()))?
                .map_err(|error| network_error("IMAP_STARTTLS_FAILED", error.to_string(), true))?;
                let plain = client.into_inner();
                self.tls_handshake(backend, plain)
                    .await
                    .map_err(starttls_stage_error)
            }
        }
    }

    /// 单次 TLS 握手：系统 TLS 或 OpenSSL 回退。
    async fn tls_handshake(
        &self,
        backend: TlsBackend,
        tcp: TcpStream,
    ) -> AppResult<CompatTlsStream> {
        match backend {
            TlsBackend::Native => tokio::time::timeout(
                self.config.timeout,
                sandbox_tls_connector().connect(&self.config.host, tcp),
            )
            .await
            .map_err(|error| timeout_error("IMAP_TLS_TIMEOUT", error.to_string()))?
            .map(|stream| CompatTlsStream::Native(Box::new(stream)))
            .map_err(|error| network_error("IMAP_TLS_FAILED", error.to_string(), true)),
            TlsBackend::OpenSsl => {
                tokio::time::timeout(self.config.timeout, connect_openssl(&self.config.host, tcp))
                    .await
                    .map_err(|error| timeout_error("IMAP_TLS_TIMEOUT", error.to_string()))?
            }
        }
    }
}

/// 构造 IMAP 隐式 TLS 连接器。
///
/// 默认使用系统根证书校验。仅当显式启用 `insecure-tls-sandbox` feature（真实协议
/// 沙箱测试，对接 GreenMail/Stalwart 自签证书）时，才接受无效证书与主机名。该 feature
/// 默认关闭，绝不进入 release/生产构建。
/// 在 IMAP TCP 连接上启用操作系统级保活探测（60s 空闲触发，15s 探测间隔）。
pub(crate) fn configure_imap_keepalive(stream: &TcpStream) {
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(Duration::from_mins(1))
        .with_interval(Duration::from_secs(15));
    let _ = socket2::SockRef::from(stream).set_tcp_keepalive(&keepalive);
}

/// 复用进程级 `TlsConnector`，仅在显式启用 `insecure-tls-sandbox` 时放开自签证书校验。
pub(crate) fn sandbox_tls_connector() -> &'static TlsConnector {
    static CONNECTOR: std::sync::OnceLock<TlsConnector> = std::sync::OnceLock::new();
    CONNECTOR.get_or_init(|| {
        let connector = TlsConnector::new();
        #[cfg(feature = "insecure-tls-sandbox")]
        let connector = connector
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true);
        connector
    })
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err receives the owned async-imap error value"
)]
/// XOAUTH2 SASL 鉴权器：首次挑战返回载荷，后续挑战回空串（失败 JSON 续谈协议）。
pub(crate) struct Xoauth2Authenticator {
    pub(crate) initial_response: Option<String>,
}

impl async_imap::Authenticator for Xoauth2Authenticator {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        self.initial_response.take().unwrap_or_default()
    }
}
