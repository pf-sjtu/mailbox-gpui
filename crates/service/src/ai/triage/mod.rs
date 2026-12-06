#![allow(clippy::wildcard_imports)]
//! AI 自动分级流水线：同步后自动下载「仅文本正文」，再按配置自动总结 + 重要度。
//!
//! - `worker`：唤醒循环（`TRIAGE_WAKE` + 10min 兜底）与防重入；
//! - `body_stage`：按账户分组的 IMAP 仅文本拉取与 blob/元数据落库；
//! - `summary_stage`：候选并发总结（与手动 `ai_summarize_message` 共用核心）。

#[allow(unused_imports)]
use super::*;

/// 正文/总结阶段共用的失败重试冷却：距上次失败 <1h 不再尝试。
pub(crate) const TRIAGE_RETRY_COOLDOWN_SECS: i64 = 3600;
/// 瞬时错误（网络断连/超时/脱敏网关）的短冷却：分钟级故障快速自愈。
pub(crate) const TRIAGE_TRANSIENT_COOLDOWN_SECS: i64 = 300;
/// 每封邮件每个阶段（正文拉取 / LLM 总结）的最大尝试次数。
pub(crate) const TRIAGE_MAX_ATTEMPTS: u32 = 3;

// 命令模块需 `pub(crate)`：`generate_handler!` 按定义模块的完整路径解析命令宏。
pub mod commands;
#[allow(unused_imports)]
pub use commands::*;
mod body_stage;
#[allow(unused_imports)]
pub(crate) use body_stage::*;
mod summary_stage;
#[allow(unused_imports)]
pub(crate) use summary_stage::*;
mod worker;
#[allow(unused_imports)]
pub(crate) use worker::*;
