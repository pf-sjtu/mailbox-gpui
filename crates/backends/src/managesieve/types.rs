use super::*;

/// `ManageSieve` 默认端口。
pub const MANAGESIEVE_PORT: u16 = 4190;

/// `ManageSieve` 连接配置（不含凭据）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManageSieveConfig {
    /// 服务器主机。
    pub host: String,
    /// 端口，默认 [`MANAGESIEVE_PORT`]。
    pub port: u16,
    /// 连接超时。
    pub timeout: Duration,
}

/// 服务端能力（来自初始问候或 `CAPABILITY`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManageSieveCapabilities {
    /// 支持的 SASL 机制（大写）。
    pub sasl: Vec<String>,
    /// 支持的 Sieve 扩展。
    pub sieve_extensions: Vec<String>,
    /// 是否支持 STARTTLS。
    pub starttls: bool,
    /// 实现名/版本。
    pub implementation: Option<String>,
    /// 服务端宣告的 `MAXREDIRECTS` 等其他能力原样保留。
    pub version: Option<String>,
}

impl ManageSieveCapabilities {
    /// 是否支持某 SASL 机制（大小写不敏感）。
    #[must_use]
    pub fn supports_sasl(&self, mechanism: &str) -> bool {
        self.sasl.iter().any(|m| m.eq_ignore_ascii_case(mechanism))
    }

    /// 是否支持某 Sieve 扩展（大小写不敏感）。
    #[must_use]
    pub fn supports_extension(&self, extension: &str) -> bool {
        self.sieve_extensions
            .iter()
            .any(|e| e.eq_ignore_ascii_case(extension))
    }
}

/// `ManageSieve` 命令应答状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManageSieveStatus {
    /// `OK`。
    Ok,
    /// `NO`，带可选响应码与人读信息。
    No {
        /// 方括号响应码，如 `QUOTA`、`NONEXISTENT`。
        code: Option<String>,
        /// 人读信息。
        message: String,
    },
    /// `BYE`。
    Bye {
        /// 方括号响应码。
        code: Option<String>,
        /// 人读信息。
        message: String,
    },
}

/// 远端脚本名和当前激活标记。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ManageSieveScript {
    /// 服务端原始名称。
    pub name: String,
    /// 是否为当前激活脚本。
    pub active: bool,
}

/// 激活操作最终核对结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ManageSieveActivation {
    /// 已通过远端清单确认。
    Active,
    /// 服务端明确拒绝且尚未激活该版本。
    Rejected,
    /// 初始快照已过时，或确认了另一个脚本处于激活状态。
    Conflict,
    /// 写入后连接中断，且无法核对远端。
    Unknown,
}

/// 一次激活的快照。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ManageSieveDeployment {
    /// 目标脚本版本。
    pub script_name: String,
    /// 开始修改前的当前脚本。
    pub previous_active: Option<String>,
    /// 最近确认的远端激活脚本。
    pub active: Option<String>,
    /// 激活结果。
    pub status: ManageSieveActivation,
}
