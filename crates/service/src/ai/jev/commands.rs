//! Jev 评分的 应用命令与连通性测试。

use super::*;
use serde_json::json;

/// 读取 Jev 配置（含内置默认/备用网关，供前端「恢复默认 / 切换备用」）。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub fn jev_config_get() -> Result<JevConfigStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    jev_config_status_from_config(&config, &secrets)
}

/// 写入 Jev 配置；API key 只进 keyring。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
#[allow(clippy::unused_async, reason = "保留原业务入口的异步签名")]
pub async fn jev_config_set(request: JevConfigSetRequestDto) -> Result<JevConfigStatusDto, String> {
    require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let mut probe = config.clone();
    // `request.into_config()` 只产出非敏感字段；API key 由 `apply_jev_config` 直接写 keyring。
    apply_jev_config(&mut probe, &secrets, request).map_err(|error| error.to_string())?;
    let jev = probe.jev.clone();
    let config = AppConfig::update_at_paths(&paths, |stored| {
        stored.jev = jev.clone();
        stored.llm.privacy_notice_acknowledged = probe.llm.privacy_notice_acknowledged;
    })
    .map_err(|error| error.to_string())?;
    jev_config_status_from_config(&config, &secrets)
}

/// 连通性测试：**真发一次判定**（`/models` 之类的目录探测不适用——Jev 不是 chat 模型）。
///
/// 用两个固定样本验证「通道可用」且「能区分档位」：验证码邮件应接近 0 档，
/// 对账单类应明显更高。样本是本地合成的，不含真实邮件内容。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub async fn jev_config_test(request: JevConfigSetRequestDto) -> Result<JevTestDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let mut config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let api_key = request.api_key.clone();
    let mut probe = config.clone();
    apply_jev_config(&mut probe, &secrets, request).map_err(|error| error.to_string())?;
    let client = probe
        .jev
        .client_config()
        .map_err(|error| error.to_string())?;
    let endpoint = client.endpoint_url().to_string();
    let key = api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            secrets
                .get_secret(&jev_api_key_target())
                .ok()
                .flatten()
                .filter(|value| !value.trim().is_empty())
        });
    config.jev = probe.jev.clone();
    let session = crate::ai::deid_session_for_ai_task(&config)
        .await
        .map_err(|error| error.clone())?;
    let state = json!({
        "sample_code": "主题：Your authentication code\n发件人：no-reply@example.com\n正文：Your verification code is 123456. It expires in 10 minutes.",
        "sample_statement": "主题：保证金综合账户 - 证券日结单 2026/09/23\n发件人：no_reply@stmt.example.com\n正文：附件为您的保证金综合账户(8065) 证券日结单，请查阅。",
    });
    let questions = jev_questions(
        &["sample_code".to_owned(), "sample_statement".to_owned()],
        mailbox_storage::JevGradeStage::Body,
    );
    let answers = crate::ai::llm_send_jev(&session, &client, key.as_deref(), &state, &questions)
        .await
        .map_err(|error| error.to_string());
    let levels = |answers: &serde_json::Value, key: &str| -> Option<u8> {
        mailbox_core::parse_jev_score(answers.get(key)?, jev_level_count())
            .ok()
            .map(|score| score.level)
    };
    Ok(match answers {
        Ok(answers) => JevTestDto {
            ok: true,
            sample_level: levels(&answers, "sample_code"),
            statement_level: levels(&answers, "sample_statement"),
            emulated: answers
                .pointer("/sample_code/emulated")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            endpoint,
            error: None,
        },
        Err(error) => JevTestDto {
            ok: false,
            sample_level: None,
            statement_level: None,
            emulated: false,
            endpoint,
            error: Some(error),
        },
    })
}

/// Jev 流水线状态：待评分数量、已完成分级数量、最近一轮结果。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn jev_status() -> Result<JevStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    build_jev_status(&config).await
}

/// 立即跑一轮（手动触发；不要求 `enabled`，但仍受隐私声明与客户端配置约束）。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn jev_rank_now() -> Result<JevStatusDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let mut config = AppConfig::load_default().map_err(|error| error.to_string())?;
    config.jev.enabled = true;
    let _ = run_jev_round(&config).await;
    build_jev_status(&config).await
}

/// 组装状态 DTO。
pub(crate) async fn build_jev_status(config: &AppConfig) -> Result<JevStatusDto, String> {
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let (pending_envelope, pending_body, graded_envelope, graded_body) = db
        .read(mailbox_storage::MailboxStore::count_jev_grades)
        .await
        .map_err(|error| error.to_string())?;
    let (written, skipped, failed) = jev_last_outcome();
    Ok(JevStatusDto {
        enabled: config.jev.enabled,
        running: jev_is_running(),
        pending: pending_envelope.saturating_add(pending_body),
        graded_envelope,
        graded_body,
        last_round_epoch: jev_last_round_epoch(),
        rate_limited_seconds: jev_rate_limited_seconds(now_epoch_secs()),
        last_written: written,
        last_skipped: skipped,
        last_failed: failed,
    })
}
