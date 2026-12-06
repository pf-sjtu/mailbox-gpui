// rules 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 邮件规则条件数据。
#[derive(Debug, Clone, Deserialize)]
pub struct MailRuleConditionDto {
    /// 字段。
    pub field: String,
    /// `op`。
    pub op: String,
    /// 值。
    pub value: String,
}

/// 邮件规则操作数据。
#[derive(Debug, Clone, Deserialize)]
pub struct MailRuleActionDto {
    /// 类型。
    pub kind: String,
    /// `argument`。
    #[serde(default)]
    pub argument: String,
}

/// 邮件规则新增或更新请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MailRuleUpsertRequestDto {
    /// 标识。
    pub id: Option<String>,
    /// 账户标识。
    pub account_id: String,
    /// 名称。
    pub name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 优先级。
    pub priority: i64,
    /// `all` 或 `any`。
    pub match_kind: String,
    /// `conditions`。
    pub conditions: Vec<MailRuleConditionDto>,
    /// `actions`。
    pub actions: Vec<MailRuleActionDto>,
    /// 是否停止之后匹配。
    pub stop_after_match: bool,
}

/// 邮件规则列表请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MailRuleListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 邮件规则删除请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MailRuleDeleteRequestDto {
    /// 标识。
    pub id: String,
}

/// 邮件规则数据。
#[derive(Debug, Serialize)]
pub struct MailRuleDto {
    /// 标识。
    pub id: String,
    /// 账户标识。
    pub account_id: String,
    /// 名称。
    pub name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 优先级。
    pub priority: i64,
    /// 匹配类型。
    pub match_kind: String,
    /// `conditions`。
    pub conditions: Vec<MailRuleConditionOutDto>,
    /// `actions`。
    pub actions: Vec<MailRuleActionOutDto>,
    /// 是否停止之后匹配。
    pub stop_after_match: bool,
}

/// 邮件规则条件输出数据。
#[derive(Debug, Serialize)]
pub struct MailRuleConditionOutDto {
    /// 字段。
    pub field: String,
    /// `op`。
    pub op: String,
    /// 值。
    pub value: String,
}

/// 邮件规则操作输出数据。
#[derive(Debug, Serialize)]
pub struct MailRuleActionOutDto {
    /// 类型。
    pub kind: String,
    /// `argument`。
    pub argument: String,
}

impl MailRuleDto {
    pub(crate) fn from_rule(rule: mailbox_core::MailRule) -> Self {
        Self {
            id: rule.id.to_string(),
            account_id: rule.account_id.to_string(),
            name: rule.name,
            enabled: rule.enabled,
            priority: rule.priority,
            match_kind: rule.match_kind.as_str().to_owned(),
            conditions: rule
                .conditions
                .into_iter()
                .map(|c| MailRuleConditionOutDto {
                    field: c.field.as_storage(),
                    op: c.op.as_str().to_owned(),
                    value: c.value,
                })
                .collect(),
            actions: rule
                .actions
                .into_iter()
                .map(|a| MailRuleActionOutDto {
                    kind: a.kind.as_str().to_owned(),
                    argument: a.argument,
                })
                .collect(),
            stop_after_match: rule.stop_after_match,
        }
    }
}

/// Sieve编译请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SieveCompileRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// Sieve编译数据。
#[derive(Debug, Serialize)]
pub struct SieveCompileDto {
    /// 生成的 Sieve 脚本。
    pub script: String,
    /// 规则数量。
    pub rule_count: usize,
    /// 仅本地规则。
    pub local_only_rules: Vec<String>,
}

/// 转发目标列表请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct ForwardTargetListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 转发目标新增或更新请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct ForwardTargetUpsertRequestDto {
    /// 标识。
    pub id: Option<String>,
    /// 账户标识。
    pub account_id: String,
    /// 地址。
    pub address: String,
    /// `pending` / `verified` / `failed`。
    pub status: String,
    /// 保留副本。
    pub keep_copy: bool,
}

/// 转发目标删除请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct ForwardTargetDeleteRequestDto {
    /// 标识。
    pub id: String,
}

/// 转发目标数据。
#[derive(Debug, Serialize)]
pub struct ForwardTargetDto {
    /// 标识。
    pub id: String,
    /// 账户标识。
    pub account_id: String,
    /// 地址。
    pub address: String,
    /// 状态。
    pub status: String,
    /// 保留副本。
    pub keep_copy: bool,
}

impl ForwardTargetDto {
    pub(crate) fn from_target(target: mailbox_core::ForwardTarget) -> Self {
        Self {
            id: target.id.to_string(),
            account_id: target.account_id.to_string(),
            address: target.address,
            status: target.status.as_str().to_owned(),
            keep_copy: target.keep_copy,
        }
    }
}

/// 规则预览请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct RulesPreviewRequestDto {
    /// 邮件标识。
    pub message_id: String,
}

/// 规则预览操作数据。
#[derive(Debug, Serialize)]
pub struct RulesPreviewActionDto {
    /// 类型。
    pub kind: String,
    /// `argument`。
    pub argument: String,
}

/// 休假回复检查请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct VacationCheckRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 收件人。
    pub recipient: String,
    /// 当前是否在 vacation 生效期内（期限由调用方按当前时间判定）。
    pub active: bool,
    /// 当前Unix 秒。
    pub now_epoch_secs: i64,
    /// 去重窗口秒数（默认 1 天）。
    pub dedup_window_secs: Option<i64>,
}

/// Sieve部署请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SieveDeployRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// `ManageSieve` 主机（通常与 IMAP 同主机）。
    pub sieve_host: String,
    /// 端口，默认 4190。
    pub sieve_port: Option<u16>,
    /// 登录用户名。
    pub username: String,
    /// 版本名前缀，默认 `mailbox-rules`。
    pub script_name: Option<String>,
    /// 快照。
    pub snapshot: Option<SieveDeploySnapshotDto>,
}

/// Sieve部署快照数据。
#[derive(Debug, Clone, Deserialize)]
pub struct SieveDeploySnapshotDto {
    /// 活动脚本名称。
    pub active_script_name: Option<String>,
    /// 拟议脚本。
    pub proposed_script: String,
}

/// Sieve部署数据。
#[derive(Debug, Serialize)]
pub struct SieveDeployDto {
    /// `script`名称。
    pub script_name: String,
    /// 规则数量。
    pub rule_count: usize,
    /// 是否已部署。
    pub deployed: bool,
    /// 之前的活动。
    pub previous_active: Option<String>,
    /// 活动。
    pub active: Option<String>,
    /// 状态。
    pub status: mailbox_backends::managesieve::ManageSieveActivation,
    /// 仅本地规则。
    pub local_only_rules: Vec<String>,
}

/// Sieve恢复请求参数。
#[derive(Debug, Deserialize)]
pub struct SieveRestoreRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 预期活动。
    pub expected_active: Option<String>,
    /// 目标。
    pub target: String,
}

/// Sieve差异数据。
#[derive(Debug, Serialize)]
pub struct SieveDiffDto {
    /// 活动脚本名称。
    pub active_script_name: Option<String>,
    /// 活动脚本。
    pub active_script: Option<String>,
    /// 拟议。
    pub proposed: SieveCompileDto,
    /// 是否已变更。
    pub changed: bool,
}

/// 规则转发发送请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct RuleForwardSendRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 邮件标识。
    pub message_id: String,
    /// 转发目标地址。
    pub target: String,
    /// 最大跳数，默认 3。
    pub max_hops: Option<u32>,
}

/// 休假回复回复发送请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct VacationReplySendRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 邮件标识。
    pub message_id: String,
    /// 自动回复正文。
    pub vacation_body: String,
    /// 当前是否在 vacation 生效期内。
    pub active: bool,
    /// 当前Unix 秒。
    pub now_epoch_secs: i64,
    /// 去重窗口秒数，默认 1 天。
    pub dedup_window_secs: Option<i64>,
}
