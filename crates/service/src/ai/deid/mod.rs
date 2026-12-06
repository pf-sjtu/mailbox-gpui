#![allow(clippy::wildcard_imports)]
//! AI 外发脱敏网关（ai-deid-gateway design D4 / spec「所有 AI 外发路径必须经过脱敏网关」）。
//!
//! `DeidSession` 是一次 AI 任务的脱敏上下文：[`prepare_ai_text`] 把要发给 LLM 的
//! 组合文本（主题 + 发件人 + 正文等，单坐标系）替换成 `[[KIND_n]]` 占位符并登记
//! allowed 集合；[`restore_ai_output`] 在结果落库/回前端前把占位符还原为原文。
//! `config.deid.enabled=false` 时 session 为透传模式，行为与原路径一致。
//!
//! fail-closed：enabled 时服务不可达 / token 读取失败 / 协议不兼容 / span 重叠越界 /
//! `npu_active=false` 且未允许降级 → 结构化 `DEID_*` 错误，任何文本都不会发往 LLM。

use super::telemetry::{Measurement, Phase, Pipeline};
#[allow(clippy::wildcard_imports)]
use super::*;
pub(crate) use mailbox_core::AppResult;
pub(crate) use mailbox_core::deid::{self, DeidClient};
pub(crate) use mailbox_storage::DbService;
pub(crate) use std::collections::{HashMap, HashSet};
pub(crate) use std::time::Duration;

mod archive;
mod commands;
mod detect;
mod jev_send;
mod managed;
mod managed_proc;
#[cfg(any(windows, test))]
mod portable;
mod session;

use archive::*;
#[cfg(test)]
use commands::{apply_deid_config_request, deid_status_from_config};
#[cfg(test)]
use detect::split_detect_chunks;
use detect::*;
pub(crate) use jev_send::*;
pub(crate) use managed::deid_breaker_open;
#[allow(unused_imports)]
pub(crate) use managed::spawn_deid_server_if_enabled;
use managed::*;
pub(crate) use managed_proc::terminate_managed_server;
#[cfg(test)]
use managed_proc::{deid_probe_addrs, strip_ansi};
pub(crate) use session::*;

/// `deid_config_get`：返回配置 + `has_token`；enabled 时顺带探测 health。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回结构化业务错误。
pub async fn deid_config_get() -> Result<DeidConfigStatusDto, AppCommandErrorDto> {
    commands::deid_config_get_inner().await
}

/// 脱敏归档统计数据。
#[derive(serde::Serialize)]
pub struct DeidArchiveStatsDto {
    /// 已保存。
    #[serde(flatten)]
    pub stored: mailbox_storage::DeidStorageStats,
    /// `hash``lookups``this`运行。
    pub hash_lookups_this_run: u64,
    /// `hash`命中`this`运行。
    pub hash_hits_this_run: u64,
    /// 复用本运行。
    pub reused_this_run: u64,
}

/// 读取脱敏归档统计。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回结构化业务错误。
pub async fn deid_archive_stats_get() -> Result<DeidArchiveStatsDto, AppCommandErrorDto> {
    commands::deid_archive_stats_get_inner().await
}

/// `deid_config_set`：校验 → 写 `settings.json` `deid` 段 → 按需写/清 keyring token → 返回最新状态。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回结构化业务错误。
pub async fn deid_config_set(
    request: DeidConfigSetRequestDto,
) -> Result<DeidConfigStatusDto, AppCommandErrorDto> {
    commands::deid_config_set_inner(request).await
}

/// `deid_config_test`：用（可选）未保存的请求覆盖当前配置做连通性测试。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回结构化业务错误。
pub async fn deid_config_test(
    request: Option<DeidConfigSetRequestDto>,
) -> Result<DeidConfigTestDto, AppCommandErrorDto> {
    commands::deid_config_test_inner(request).await
}

/// `deid_token_set`：单独写 keyring（不动配置）。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回结构化业务错误。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn deid_token_set(
    request: DeidTokenSetRequestDto,
) -> Result<DeidTokenStatusDto, AppCommandErrorDto> {
    commands::deid_token_set_inner(&request)
}

/// `deid_token_clear`：删除 keyring 中的脱敏 token。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回结构化业务错误。
pub fn deid_token_clear() -> Result<DeidTokenStatusDto, AppCommandErrorDto> {
    commands::deid_token_clear_inner()
}

/// 脱敏主体。
///
/// `Message` 有邮件级档案缓存（`message_deid` 按 `(message_id, 输入哈希)` 命中）；
/// `Adhoc`（用户提示词等不落档案的输入）只写全局实体字典。
#[derive(Debug, Clone, Copy)]
pub(crate) enum DeidSubject {
    /// 输入属于某封邮件；档案可复用。
    Message { message_id: Uuid },
    /// 临时输入（如草稿要点），不读/写 `message_deid`。
    Adhoc,
}

/// 一次 AI 任务的脱敏上下文。`allowed`/`originals` 只覆盖本任务实际用过的占位符。
pub(crate) struct DeidSession {
    pipeline: Option<Pipeline>,
    model_lock_epoch: Option<u64>,
    pub(crate) enabled: bool,
    pub(crate) client: Option<DeidClient>,
    /// 建会话时的 `deid` 配置快照：detect 中途失败/按需懒启动需要它定位服务。
    pub(crate) deid_cfg: mailbox_core::DeidConfig,
    /// 懒初始化时保存读取的 keyring token。
    pub(crate) lazy_token: Option<String>,
    pub(crate) db: Option<DbService>,
    pub(crate) categories: Vec<String>,
    pub(crate) min_score: Option<f32>,
    pub(crate) allow_degraded: bool,
    pub(crate) policy_version: String,
    pub(crate) model_version: String,
    /// 本任务实际使用过的 `(KIND, ordinal)`，即 restore 的 allowed 上限。
    pub(crate) allowed: HashSet<(String, u32)>,
    /// `(KIND, ordinal)` → 完整原文；随 prepare 填充，restore 只查内存不再触库。
    pub(crate) originals: HashMap<(String, u32), String>,
}

impl DeidSession {
    fn measure(&self, phase: Phase) -> Measurement {
        Measurement::new(self.pipeline, phase)
    }

    /// 脱敏是否生效（`false` = 透传模式）。
    pub(crate) const fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn passthrough() -> Self {
        Self {
            pipeline: None,
            model_lock_epoch: crate::model_lock_epoch(),
            enabled: false,
            client: None,
            deid_cfg: mailbox_core::DeidConfig::default(),
            lazy_token: None,
            db: None,
            categories: Vec::new(),
            min_score: None,
            allow_degraded: false,
            policy_version: String::new(),
            model_version: String::new(),
            allowed: HashSet::new(),
            originals: HashMap::new(),
        }
    }
}

/// 脱敏服务 Bearer token 的 keyring target：app-level nil UUID
/// `mailbox/00000000-0000-0000-0000-000000000000/deid_token`。
pub(crate) fn deid_token_target() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::DeidToken)
}

/// 任务启动时的脱敏模式标记（`applied` / `off`），写入 `AiJobRecord.deid`。
/// enabled=true 时文本要么脱敏要么任务失败（fail-closed），故标记即 `applied`。
pub(crate) fn current_deid_badge() -> Option<String> {
    AppConfig::load_default().ok().map(|config| {
        if config.deid.enabled {
            "applied".to_owned()
        } else {
            "off".to_owned()
        }
    })
}

/// 把 `AppError` 展平为 `"CODE: message"`，写入 AI job 的 error 字段供前端按前缀映射。
pub(crate) fn deid_gate_error(error: &AppError) -> String {
    let (code, message) = match error {
        AppError::Network { code, message, .. }
        | AppError::Auth { code, message, .. }
        | AppError::Storage { code, message, .. }
        | AppError::Internal { code, message, .. } => (code.as_str(), message.as_str()),
        AppError::Validation { code, message } | AppError::NotFound { code, message } => {
            (code.as_str(), message.as_str())
        }
    };
    format!("{code}: {message}")
}

/// 读取 keyring 中的脱敏 token（同步；在 async 边界前完成，避免 `&dyn SecretStore`
/// 跨 await 导致任务 future `!Send`）。token 只存在内存，不落日志/库。
///
/// # Errors
///
/// keyring 读取失败 → `DEID_UNAVAILABLE`（fail-closed；token 不存在返回 `Ok(None)`）。
pub(crate) fn deid_token_read(secrets: &dyn SecretStore) -> AppResult<Option<String>> {
    secrets
        .get_secret(&deid_token_target())
        .map_err(|error| AppError::deid_unavailable(format!("deid token read failed: {error}")))
}

/// 还原 LLM 输出中的占位符。allowed 集合限定为本任务实际用过的占位符；
/// 集合外（含幻觉 `[[PERSON_99]]`）原样保留。
#[must_use]
pub(crate) fn restore_ai_output(session: &DeidSession, text: &str) -> String {
    if !session.enabled {
        return text.to_owned();
    }
    let timer = session.measure(Phase::Restore);
    let restored = deid::restore(text, &session.allowed, |kind, ordinal| {
        session.originals.get(&(kind.to_owned(), ordinal)).cloned()
    });
    timer.finish();
    restored
}

/// crates/service 内的 LLM 结构化出站入口：必须持有 `DeidSession`（调用点必然
/// 已经过 `prepare_ai_text`），由 `clippy.toml` `disallowed-methods` 保证新调用点
/// 无法绕过脱敏网关直调 `mailbox_core::send_llm_structured_json`。
///
/// # Errors
///
/// 同 `send_llm_structured_json`。
pub(crate) async fn llm_send(
    session: &DeidSession,
    runtime: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
    tool: &LlmToolDefinition,
) -> AppResult<String> {
    llm_send_guarded(session, runtime, api_key, request, tool, || Ok(())).await
}

/// 与 `llm_send` 共用脱敏和指标，在每次 POST 前额外检查当前设置。
#[allow(clippy::disallowed_methods)]
pub(crate) async fn llm_send_guarded(
    session: &DeidSession,
    runtime: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
    tool: &LlmToolDefinition,
    before_send: impl Fn() -> AppResult<()>,
) -> AppResult<String> {
    let timer = session.measure(Phase::Model);
    let output =
        mailbox_core::send_llm_structured_json_guarded(runtime, api_key, request, tool, || {
            let policy = before_send();
            crate::check_model_dispatch(session.model_lock_epoch)?;
            policy
        })
        .await?;
    timer.finish();
    Ok(output)
}

/// Jev 判定外发的唯一出口：与 [`llm_send`] 同级约束，必须持有 `DeidSession`。
#[allow(clippy::disallowed_methods)]
pub(crate) async fn llm_send_jev(
    session: &DeidSession,
    client: &mailbox_core::JevClientConfig,
    api_key: Option<&str>,
    state: &serde_json::Value,
    questions: &serde_json::Value,
) -> AppResult<serde_json::Value> {
    llm_send_jev_authorized(
        &session.jev_send_authorization(),
        client,
        api_key,
        state,
        questions,
    )
    .await
}

/// 脱敏启用时给 system prompt 追加占位符保留说明（同号同实体，防止模型改写）。
pub(crate) fn append_deid_hint(request: &mut LlmChatRequest, session: &DeidSession) {
    if !session.enabled() {
        return;
    }
    if let Some(system) = request
        .messages
        .iter_mut()
        .find(|m| m.role == LlmRole::System)
    {
        system.content.push_str(DEID_PLACEHOLDER_HINT);
    }
}

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
pub(crate) mod model_lock_tests;
#[cfg(test)]
mod tests;
