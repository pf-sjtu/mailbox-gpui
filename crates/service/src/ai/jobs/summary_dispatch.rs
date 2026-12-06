use super::{ensure_ai_privacy_enabled, llm_send_guarded};
use crate::ai::{deid::DeidSession, telemetry::Pipeline};
use mailbox_core::{AppConfig, AppError, AppPaths, AppResult, LlmChatRequest, LlmClientConfig};

const AUTO_SUMMARY_PAUSED: &str = "AI_AUTO_SUMMARY_PAUSED";

fn auto_summary_paused() -> AppError {
    AppError::validation(AUTO_SUMMARY_PAUSED, "automatic message summary is paused")
}

pub(super) fn check_summary_settings(paths: &AppPaths, pipeline: Pipeline) -> AppResult<AppConfig> {
    let automatic = matches!(pipeline, Pipeline::Triage);
    let latest = AppConfig::load_from_paths(paths).map_err(|error| {
        if automatic {
            auto_summary_paused()
        } else {
            error
        }
    })?;
    let privacy = ensure_ai_privacy_enabled(&latest);
    if automatic && (!latest.ai_triage.auto_summary_enabled || privacy.is_err()) {
        return Err(auto_summary_paused());
    }
    privacy?;
    Ok(latest)
}

pub(super) fn finish_summary_preparation<T>(
    paths: &AppPaths,
    pipeline: Pipeline,
    prepared: Result<T, String>,
) -> Result<Option<T>, String> {
    if prepared.is_err()
        && matches!(pipeline, Pipeline::Triage)
        && check_summary_settings(paths, pipeline).is_err()
    {
        return Ok(None);
    }
    prepared.map(Some)
}

fn check_summary_dispatch(paths: &AppPaths, pipeline: Pipeline, redacted: bool) -> AppResult<()> {
    let latest = check_summary_settings(paths, pipeline)?;
    if latest.deid.enabled && !redacted {
        // 本次准备使用旧的透传会话。脱敏已开启，必须重新准备后再发送。
        return Err(if matches!(pipeline, Pipeline::Triage) {
            auto_summary_paused()
        } else {
            AppError::validation("AI_DEID_SETTINGS_CHANGED", "请在启用脱敏后重新运行总结")
        });
    }
    Ok(())
}

pub(super) async fn dispatch_prepared_message_summary(
    deid: &DeidSession,
    runtime: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
    paths: &AppPaths,
    pipeline: Pipeline,
) -> Result<Option<String>, String> {
    let tool = mailbox_core::message_summary_submit_tool();
    let result = llm_send_guarded(deid, runtime, api_key, request, &tool, || {
        check_summary_dispatch(paths, pipeline, deid.enabled())
    })
    .await;
    summary_result(result, pipeline)
}

pub(super) fn summary_result<T>(
    result: AppResult<T>,
    pipeline: Pipeline,
) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(AppError::Validation { code, .. }) if code == AUTO_SUMMARY_PAUSED => Ok(None),
        Err(AppError::Validation { code, message }) if code == "APP_LOCKED" => {
            if matches!(pipeline, Pipeline::Triage) {
                Ok(None)
            } else {
                Err(format!("{code}: {message}"))
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
#[path = "summary_dispatch_tests.rs"]
mod tests;
