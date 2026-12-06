use super::*;

/// DNS SRV 服务类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrvService {
    /// `_imaps._tcp`，隐式 TLS IMAP。
    Imaps,
    /// `_imap._tcp`，STARTTLS IMAP。
    Imap,
    /// `_smtps._tcp`，隐式 TLS SMTP。
    Smtps,
    /// `_submission._tcp`，STARTTLS SMTP submission。
    Submission,
}

/// DNS SRV 记录候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrvRecord {
    /// 服务类型。
    pub service: SrvService,
    /// SRV priority，数值越小优先级越高。
    pub priority: u16,
    /// SRV weight，同 priority 下数值越大越优先。
    pub weight: u16,
    /// 目标主机。
    pub target: String,
    /// 目标端口。
    pub port: u16,
}

/// DNS MX 记录候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MxRecord {
    /// MX preference，数值越小优先级越高。
    pub preference: u16,
    /// 交换服务器主机。
    pub exchange: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ClientConfigXml {
    #[serde(rename = "emailProvider")]
    pub(crate) email_provider: EmailProviderXml,
}

#[derive(Debug, Deserialize)]
pub(crate) struct EmailProviderXml {
    #[serde(rename = "domain", default)]
    pub(crate) domains: Vec<String>,
    #[serde(rename = "incomingServer", default)]
    pub(crate) incoming_servers: Vec<ServerXml>,
    #[serde(rename = "outgoingServer", default)]
    pub(crate) outgoing_servers: Vec<ServerXml>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ServerXml {
    #[serde(rename = "@type")]
    pub(crate) server_type: String,
    pub(crate) hostname: String,
    pub(crate) port: u16,
    #[serde(rename = "socketType")]
    pub(crate) socket_type: String,
    pub(crate) authentication: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MicrosoftAutodiscoverXml {
    #[serde(rename = "Response")]
    pub(crate) response: MicrosoftAutodiscoverResponseXml,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MicrosoftAutodiscoverResponseXml {
    #[serde(rename = "Account")]
    pub(crate) account: Option<MicrosoftAutodiscoverAccountXml>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MicrosoftAutodiscoverAccountXml {
    #[serde(rename = "Protocol", default)]
    pub(crate) protocols: Vec<MicrosoftAutodiscoverProtocolXml>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MicrosoftAutodiscoverProtocolXml {
    #[serde(rename = "Type")]
    pub(crate) protocol_type: String,
    #[serde(rename = "Server")]
    pub(crate) server: Option<String>,
    #[serde(rename = "Port")]
    pub(crate) port: Option<u16>,
    #[serde(rename = "SSL")]
    pub(crate) ssl: Option<String>,
}
