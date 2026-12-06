use super::*;

pub(crate) const POP3_INBOX_PATH: &str = "INBOX";

/// POP3 连接配置。密码或授权码不应放入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pop3ConnectionConfig {
    /// 所属账户。
    pub account_id: AccountId,
    /// POP3 服务器主机。
    pub host: String,
    /// POP3 服务器端口。
    pub port: u16,
    /// TLS 模式。
    pub security: SocketSecurity,
    /// 连接超时。
    pub timeout: Duration,
}

/// POP3 鉴权材料。调用者负责从 keyring 读取，不应持久化本结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pop3Auth<'a> {
    /// 登录用户名。
    pub username: &'a str,
    /// 密码或授权码。
    pub secret: &'a str,
}

/// POP3 `MailBackend` 适配器持有的鉴权材料。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pop3BackendAuth {
    /// 登录用户名。
    pub username: String,
    /// 密码或授权码。
    pub secret: String,
}

/// POP3 邮箱统计。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pop3Stat {
    /// 邮件数量。
    pub count: u32,
    /// 邮箱总字节数。
    pub size: u64,
}

/// POP3 单封邮件的 UIDL 与大小元数据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pop3MessageMeta {
    /// POP3 会话内序号。
    pub number: u32,
    /// 服务端 UIDL。
    pub uidl: String,
    /// `LIST` 返回的字节数；服务端缺失时为空。
    pub size: Option<u64>,
}
