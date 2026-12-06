use super::*;

/// POP3 低层客户端。
#[derive(Debug, Clone)]
pub struct Pop3Client {
    pub(crate) config: Pop3ConnectionConfig,
    pub(crate) proxy: Option<crate::proxy_tunnel::ProxyTunnelTarget>,
    #[cfg(feature = "insecure-tls-sandbox")]
    pub(crate) loopback_root_der: Option<Vec<u8>>,
    #[cfg(test)]
    pub(crate) loopback_fixture: bool,
}

impl Pop3Client {
    /// 创建 POP3 客户端（无代理）。
    #[must_use]
    pub const fn new(config: Pop3ConnectionConfig) -> Self {
        Self {
            config,
            proxy: None,
            #[cfg(feature = "insecure-tls-sandbox")]
            loopback_root_der: None,
            #[cfg(test)]
            loopback_fixture: false,
        }
    }

    /// 创建带账户级代理隧道的 POP3 客户端。
    #[must_use]
    pub const fn with_proxy(
        config: Pop3ConnectionConfig,
        proxy: crate::proxy_tunnel::ProxyTunnelTarget,
    ) -> Self {
        Self {
            config,
            proxy: Some(proxy),
            #[cfg(feature = "insecure-tls-sandbox")]
            loopback_root_der: None,
            #[cfg(test)]
            loopback_fixture: false,
        }
    }

    /// 为本地 POP3 TLS 回环测试附加一个仅在该客户端有效的 CA。
    ///
    /// # Errors
    /// 仅允许回环 IP、隐式 TLS 及直连配置。
    #[cfg(feature = "insecure-tls-sandbox")]
    pub fn with_loopback_tls_root(mut self, der: Vec<u8>) -> AppResult<Self> {
        if !self
            .config
            .host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
            || self.config.security != SocketSecurity::Ssl
            || self.proxy.is_some()
        {
            return Err(AppError::validation(
                "POP3_FIXTURE_ENDPOINT_INVALID",
                "仅允许回环 POP3 TLS 测试端点",
            ));
        }
        self.loopback_root_der = Some(der);
        Ok(self)
    }

    /// 登录并返回邮箱统计。
    ///
    /// # Errors
    ///
    /// 当连接、TLS、鉴权或 STAT 命令失败时返回错误。
    pub async fn stat(&self, auth: &Pop3Auth<'_>) -> AppResult<Pop3Stat> {
        let mut session = self.login(auth).await?;
        let line = session.command_single("STAT").await?;
        let stat = parse_stat_line(&line)?;
        session.quit().await;
        Ok(stat)
    }

    /// 登录并列出 UIDL/LIST 元数据。
    ///
    /// # Errors
    ///
    /// 当连接、鉴权、UIDL 或 LIST 命令失败时返回错误。
    pub async fn list_messages(&self, auth: &Pop3Auth<'_>) -> AppResult<Vec<Pop3MessageMeta>> {
        let mut session = self.login(auth).await?;
        let uidl_lines = session.command_multiline("UIDL").await?;
        let list_lines = session.command_multiline("LIST").await?;
        session.quit().await;
        merge_uidl_and_list(&uidl_lines, &list_lines)
    }

    /// 登录并按 POP3 序号取回头部与前 `lines` 行正文（`TOP <number> <lines>`）。
    ///
    /// # Errors
    ///
    /// 当序号非法、连接、鉴权或服务器不支持 `TOP`（返回 `-ERR`）时返回错误。
    pub async fn top_headers(
        &self,
        auth: &Pop3Auth<'_>,
        number: u32,
        lines: u32,
    ) -> AppResult<String> {
        if number == 0 {
            return Err(AppError::validation(
                "POP3_MESSAGE_NUMBER_INVALID",
                "pop3 message number starts at 1",
            ));
        }
        let mut session = self.login(auth).await?;
        let raw_lines = session
            .command_multiline(&format!("TOP {number} {lines}"))
            .await?;
        session.quit().await;
        Ok(raw_lines.join("\r\n"))
    }

    /// 登录并按 POP3 序号取回完整 RFC 5322 原文。
    ///
    /// # Errors
    ///
    /// 当连接、鉴权或 RETR 命令失败时返回错误。
    pub async fn retrieve_message(&self, auth: &Pop3Auth<'_>, number: u32) -> AppResult<String> {
        if number == 0 {
            return Err(AppError::validation(
                "POP3_MESSAGE_NUMBER_INVALID",
                "pop3 message number starts at 1",
            ));
        }
        let mut session = self.login(auth).await?;
        let lines = session.command_multiline(&format!("RETR {number}")).await?;
        session.quit().await;
        Ok(lines.join("\r\n"))
    }

    pub(crate) async fn login(&self, auth: &Pop3Auth<'_>) -> AppResult<Pop3Session> {
        if self.config.host.trim().is_empty() {
            return Err(AppError::validation(
                "POP3_HOST_EMPTY",
                "pop3 host must not be empty",
            ));
        }
        let tcp = connect_tcp(&self.config, self.proxy.as_ref()).await?;
        #[cfg(test)]
        if self.loopback_fixture {
            assert_eq!(self.config.host, "127.0.0.1");
            assert!(self.proxy.is_none());
            let mut session = Pop3Session::new(NetworkStream::Plain(tcp), self.config.timeout);
            session.read_greeting().await?;
            session
                .command_single(&format!("USER {}", auth.username))
                .await?;
            session
                .command_single(&format!("PASS {}", auth.secret))
                .await?;
            return Ok(session);
        }
        let stream = match self.config.security {
            SocketSecurity::Ssl => {
                let tls = self.connect_implicit_tls(tcp).await?;
                NetworkStream::Tls(Box::new(tls))
            }
            SocketSecurity::Starttls => NetworkStream::Plain(tcp),
        };
        let mut session = Pop3Session::new(stream, self.config.timeout);
        session.read_greeting().await?;
        if self.config.security == SocketSecurity::Starttls {
            session = session.starttls(&self.config.host).await?;
        }
        session
            .command_single(&format!("USER {}", auth.username))
            .await?;
        session
            .command_single(&format!("PASS {}", auth.secret))
            .await
            .map_err(|error| match error {
                AppError::Network { .. } => error,
                _ => auth_error("POP3_LOGIN_FAILED", error.to_string()),
            })?;
        Ok(session)
    }

    async fn connect_implicit_tls(&self, tcp: TcpStream) -> AppResult<TlsStream<TcpStream>> {
        #[cfg(feature = "insecure-tls-sandbox")]
        if let Some(der) = &self.loopback_root_der {
            let root = async_native_tls::Certificate::from_der(der)
                .map_err(|error| protocol_error("POP3_FIXTURE_CA_INVALID", error.to_string()))?;
            let connector = TlsConnector::new().add_root_certificate(root);
            return connect_with_tls(connector, &self.config.host, tcp, self.config.timeout).await;
        }
        connect_tls(&self.config.host, tcp, self.config.timeout).await
    }
}
