use super::*;

/// 隧道代理目标（含可选凭据，调用方从 keyring 注入密码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyTunnelTarget {
    /// 代理类型。
    pub kind: ProxyKind,
    /// 代理主机。
    pub host: String,
    /// 代理端口。
    pub port: u16,
    /// 可选用户名。
    pub username: Option<String>,
    /// 可选密码。
    pub password: Option<String>,
}

impl ProxyTunnelTarget {
    /// 从账户级 `AccountProxyConfig` 与可选密码构造代理隧道目标；host 为空时返回 `None`。
    #[must_use]
    pub fn from_account_proxy(
        config: &mailbox_core::AccountProxyConfig,
        password: Option<String>,
    ) -> Option<Self> {
        let host = config.host.trim();
        if host.is_empty() {
            return None;
        }
        Some(Self {
            kind: config.kind,
            host: host.to_owned(),
            port: config.port,
            username: config.username.clone(),
            password,
        })
    }
}

/// 连接目标主机：无代理时直连，有代理时经隧道协商后返回指向目标的 `TcpStream`。
///
/// # Errors
///
/// 当连接、超时或隧道协商失败时返回带分类的错误。
pub async fn connect_target(
    target_host: &str,
    target_port: u16,
    proxy: Option<&ProxyTunnelTarget>,
    timeout: Duration,
) -> AppResult<TcpStream> {
    let Some(proxy) = proxy else {
        return dial(target_host, target_port, timeout).await;
    };
    let mut stream = dial(&proxy.host, proxy.port, timeout)
        .await
        .map_err(reclassify_proxy_unreachable)?;
    // 协商阶段也必须受超时保护，否则挂死/半开代理会永久阻塞该任务。
    let handshake = async {
        match proxy.kind {
            ProxyKind::Socks5 => {
                socks5_handshake(&mut stream, proxy, target_host, target_port).await
            }
            ProxyKind::Http => http_connect(&mut stream, proxy, target_host, target_port).await,
        }
    };
    tokio::time::timeout(timeout, handshake)
        .await
        .map_err(|error| network_error("PROXY_HANDSHAKE_TIMEOUT", error.to_string(), true))??;
    Ok(stream)
}

/// 建立 TCP 连接。错误码保持中性：直连失败不能被报告成「代理」问题；
/// 经代理拨号时由 `reclassify_proxy_unreachable` 改写为代理类错误。
pub(crate) async fn dial(host: &str, port: u16, timeout: Duration) -> AppResult<TcpStream> {
    tokio::time::timeout(timeout, TcpStream::connect((host, port)))
        .await
        .map_err(|error| network_error("CONNECTION_TIMEOUT", error.to_string(), true))?
        .map_err(|error| network_error("CONNECTION_FAILED", error.to_string(), true))
}

pub(crate) fn reclassify_proxy_unreachable(error: AppError) -> AppError {
    match error {
        AppError::Network { message, .. } => AppError::Network {
            code: "PROXY_OR_HOST_UNREACHABLE".to_owned(),
            message,
            retryable: true,
        },
        other => other,
    }
}
