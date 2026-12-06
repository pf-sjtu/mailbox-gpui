use super::*;

/// SMTP 连接配置。密码与 token 不应放入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SmtpConnectionConfig {
    /// SMTP 服务器主机。
    pub host: String,
    /// SMTP 服务器端口。
    pub port: u16,
    /// TLS 模式。
    pub security: SocketSecurity,
    /// 连接超时。
    pub timeout: Duration,
}

/// SMTP 鉴权材料。调用者负责从 keyring 读取，不应持久化本结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpAuth<'a> {
    /// 登录用户名。
    pub username: &'a str,
    /// 密码、授权码或后续 `OAuth2` secret。
    pub secret: &'a str,
}

/// SMTP `MailBackend` 适配器持有的鉴权材料。
///
/// 调用者负责从 keyring 读取并注入；本结构只用于运行期，不应序列化或入库。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpBackendAuth {
    /// 登录用户名。
    pub username: String,
    /// 密码、授权码或后续 `OAuth2` secret。
    pub secret: String,
}

/// 基于 `lettre` 的 SMTP 客户端。
#[derive(Debug, Clone)]
pub struct SmtpClient {
    pub(crate) config: SmtpConnectionConfig,
    pub(crate) proxy: Option<crate::proxy_tunnel::ProxyTunnelTarget>,
}

/// 只负责发送的 SMTP `MailBackend` 实现。
#[derive(Debug, Clone)]
pub struct SmtpBackend {
    pub(crate) client: SmtpClient,
    pub(crate) auth: SmtpBackendAuth,
}
