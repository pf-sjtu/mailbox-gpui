#![allow(clippy::wildcard_imports)]
//! Jev（TypeSafe System One）先验评分流水线。
//!
//! 与主 AI 分诊（`ai::triage`）的关系：
//! - **Jev 先跑**：邮件一落库就凭信封（主题/发件人/时间/附件名/snippet）评一次分，
//!   正文到手后再用正文评第二次并覆盖；
//! - **LLM 覆盖**：主分诊拿到 `status='done' + grade_source='llm'` 后，Jev 永不再写；
//! - 两者共用 `message_ai_summaries` 与同一套 0~5 判据，来源由 `grade_source` 区分。
//!
//! - `worker`：`JEV_WAKE` + 心跳兜底扫描与防重入；
//! - `rank`：候选 → 文本（信封级/正文级）→ 脱敏 → 判定 → 写库；
//! - `prompts`：判据与提问构造（必须与 LLM 通道逐条一致）。

#[allow(unused_imports)]
use super::*;

// 命令模块需 `pub(crate)`：`generate_handler!` 按定义模块的完整路径解析命令宏。
pub mod commands;
#[allow(unused_imports)]
pub use commands::*;
mod prompts;
#[allow(unused_imports)]
pub(crate) use prompts::*;
mod rank;
#[allow(unused_imports)]
pub(crate) use rank::*;
mod worker;
#[allow(unused_imports)]
pub(crate) use worker::*;
