use super::*;

/// `ManageSieve` 网络客户端。
#[derive(Debug, Clone)]
pub struct ManageSieveClient {
    pub(crate) config: ManageSieveConfig,
    pub(crate) proxy: Option<crate::proxy_tunnel::ProxyTunnelTarget>,
}

pub(crate) type SieveStream = TlsStream<TcpStream>;

impl ManageSieveClient {
    /// 创建客户端（无代理）。
    #[must_use]
    pub const fn new(config: ManageSieveConfig) -> Self {
        Self {
            config,
            proxy: None,
        }
    }

    /// 创建带显式代理隧道的 `ManageSieve` 客户端。
    #[must_use]
    pub const fn with_proxy(
        config: ManageSieveConfig,
        proxy: crate::proxy_tunnel::ProxyTunnelTarget,
    ) -> Self {
        Self {
            config,
            proxy: Some(proxy),
        }
    }

    /// 按可选 `AccountProxyConfig` 构造客户端（空 host 自动回退直连）。
    #[must_use]
    pub fn with_account_proxy(
        config: ManageSieveConfig,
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

    /// 探测服务端能力：TCP 连接读取初始问候并解析。
    ///
    /// # Errors
    ///
    /// 当连接、超时或读取失败时返回错误。
    pub async fn probe_capabilities(&self) -> AppResult<ManageSieveCapabilities> {
        let mut stream = self.connect_tcp().await?;
        let greeting = read_response(&mut stream).await?;
        let _ = stream.shutdown().await;
        Ok(parse_capabilities(&greeting))
    }

    /// 建立 STARTTLS 会话后进行 SASL PLAIN 鉴权。
    pub(crate) async fn authenticated_session(
        &self,
        username: &str,
        password: &str,
    ) -> AppResult<SieveStream> {
        let mut tcp = self.connect_tcp().await?;
        let greeting = read_response(&mut tcp).await?;
        let caps = parse_capabilities(&greeting);
        if !caps.starttls {
            return Err(protocol_error(
                "MANAGESIEVE_NO_STARTTLS",
                "server does not advertise STARTTLS",
            ));
        }
        write_line(&mut tcp, "STARTTLS").await?;
        expect_ok(&mut tcp, "STARTTLS").await?;
        let mut tls = TlsConnector::new()
            .connect(&self.config.host, tcp)
            .await
            .map_err(|error| network_error("MANAGESIEVE_TLS_FAILED", error.to_string()))?;
        // TLS 后服务端会重发能力，读取并丢弃直到 OK。
        let capabilities = read_response(&mut tls).await?;
        if !parse_capabilities(&capabilities).supports_sasl("PLAIN") {
            return Err(protocol_error(
                "MANAGESIEVE_AUTH_UNSUPPORTED",
                "服务端 TLS 会话未声明 PLAIN 鉴权",
            ));
        }
        self.authenticate_plain(&mut tls, username, password)
            .await?;
        Ok(tls)
    }

    pub(crate) async fn authenticate_plain(
        &self,
        stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
        username: &str,
        password: &str,
    ) -> AppResult<()> {
        use base64::Engine;
        let payload = format!("\0{username}\0{password}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(payload.as_bytes());
        write_line(stream, &format!("AUTHENTICATE \"PLAIN\" \"{encoded}\"")).await?;
        expect_ok(stream, "AUTHENTICATE").await
    }

    pub(crate) async fn checkscript(
        &self,
        stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
        script: &str,
    ) -> AppResult<()> {
        let header = checkscript_command(script.len());
        stream
            .write_all(header.as_bytes())
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        stream
            .write_all(script.as_bytes())
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        stream
            .write_all(b"\r\n")
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        stream
            .flush()
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        expect_ok(stream, "CHECKSCRIPT").await
    }

    pub(crate) async fn putscript(
        &self,
        stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
        name: &str,
        script: &str,
    ) -> AppResult<()> {
        let header = putscript_command(name, script.len());
        stream
            .write_all(header.as_bytes())
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        stream
            .write_all(script.as_bytes())
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        stream
            .write_all(b"\r\n")
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        stream
            .flush()
            .await
            .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
        expect_ok(stream, "PUTSCRIPT").await
    }

    pub(crate) async fn connect_tcp(&self) -> AppResult<TcpStream> {
        if self.config.host.trim().is_empty() {
            return Err(AppError::validation(
                "MANAGESIEVE_HOST_EMPTY",
                "managesieve host must not be empty",
            ));
        }
        crate::proxy_tunnel::connect_target(
            &self.config.host,
            self.config.port,
            self.proxy.as_ref(),
            self.config.timeout,
        )
        .await
    }
}

pub(crate) async fn write_line<S>(stream: &mut S, line: &str) -> AppResult<()>
where
    S: AsyncWriteExt + Unpin,
{
    stream
        .write_all(format!("{line}\r\n").as_bytes())
        .await
        .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))?;
    stream
        .flush()
        .await
        .map_err(|error| network_error("MANAGESIEVE_WRITE_FAILED", error.to_string()))
}

pub(crate) async fn read_response<S>(stream: &mut S) -> AppResult<String>
where
    S: AsyncReadExt + Unpin,
{
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        let read = stream
            .read(&mut chunk)
            .await
            .map_err(|error| network_error("MANAGESIEVE_READ_FAILED", error.to_string()))?;
        if read == 0 {
            return Err(network_error(
                "MANAGESIEVE_RESPONSE_CLOSED",
                "服务端在命令响应结束前关闭连接",
            ));
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.len() > 65_536 {
            return Err(protocol_error(
                "MANAGESIEVE_RESPONSE_TOO_LARGE",
                "服务端命令响应超过限制",
            ));
        }
        let text = String::from_utf8_lossy(&buffer);
        if response_complete(&text) {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

/// 判断已读到完整应答：出现以 OK/NO/BYE 起始的行。
pub(crate) fn response_complete(text: &str) -> bool {
    text.split_inclusive("\r\n")
        .any(|line| line.ends_with("\r\n") && parse_response_status(line).is_some())
}

pub(crate) async fn expect_ok<S>(stream: &mut S, command: &str) -> AppResult<()>
where
    S: AsyncReadExt + Unpin,
{
    let response = read_response(stream).await?;
    let status = response
        .lines()
        .find_map(parse_response_status)
        .ok_or_else(|| {
            protocol_error(
                "MANAGESIEVE_NO_STATUS",
                format!("no status line for {command}: {response}"),
            )
        })?;
    match status {
        ManageSieveStatus::Ok => Ok(()),
        ManageSieveStatus::No { code, message } | ManageSieveStatus::Bye { code, message } => {
            Err(protocol_error(
                "MANAGESIEVE_COMMAND_REJECTED",
                format!(
                    "{command} rejected{}: {message}",
                    code.map(|c| format!(" [{c}]")).unwrap_or_default()
                ),
            ))
        }
    }
}
