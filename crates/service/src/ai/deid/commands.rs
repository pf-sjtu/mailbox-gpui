#![allow(clippy::wildcard_imports)]
use super::*;

const DEID_TEST_SAMPLE: &str = "张三 的手机号是 13912345678，邮箱 zhangsan@example.com，详情见 https://internal.example.com/list?token=abc";

pub(super) async fn deid_archive_stats_get_inner() -> Result<DeidArchiveStatsDto, AppCommandErrorDto>
{
    use std::sync::atomic::Ordering;
    require_app_unlocked().map_err(deid_command_locked)?;
    let store = crate::database::service().map_err(AppCommandErrorDto::from_app_error)?;
    let stored = store
        .read(MailboxStore::deid_storage_stats)
        .await
        .map_err(AppCommandErrorDto::from_app_error)?;
    require_app_unlocked().map_err(deid_command_locked)?;
    // 先读较下游的计数，避免并发命中时展示成功数高于尝试数。
    let reused_this_run = ARCHIVE_REUSED.load(Ordering::SeqCst);
    let hash_hits_this_run = ARCHIVE_HASH_HITS.load(Ordering::SeqCst);
    let hash_lookups_this_run = ARCHIVE_LOOKUPS.load(Ordering::SeqCst);
    Ok(DeidArchiveStatsDto {
        stored,
        hash_lookups_this_run,
        hash_hits_this_run,
        reused_this_run,
    })
}

/// `deid_config_get`：返回配置 + `has_token`；enabled 时顺带探测 health。
pub(super) async fn deid_config_get_inner() -> Result<DeidConfigStatusDto, AppCommandErrorDto> {
    let config = AppConfig::load_default().map_err(AppCommandErrorDto::from_app_error)?;
    let secrets = AppSecretStore;
    Ok(deid_status_from_config(&config, &secrets).await)
}

/// `deid_config_set`：校验 → 写 `settings.json` `deid` 段 → 按需写/清 keyring token → 返回最新状态。
pub(super) async fn deid_config_set_inner(
    request: DeidConfigSetRequestDto,
) -> Result<DeidConfigStatusDto, AppCommandErrorDto> {
    require_app_unlocked().map_err(deid_command_locked)?;
    let paths = AppPaths::default_paths().map_err(AppCommandErrorDto::from_app_error)?;
    let mut config =
        AppConfig::load_from_paths(&paths).map_err(AppCommandErrorDto::from_app_error)?;
    let old_deid = config.deid.clone();
    apply_deid_config_request(&mut config.deid, &request)
        .map_err(AppCommandErrorDto::from_app_error)?;
    let secrets = AppSecretStore;
    if request.clear_token.unwrap_or(false) {
        secrets
            .delete_secret(&deid_token_target())
            .map_err(AppCommandErrorDto::from_app_error)?;
    } else if let Some(token) = request
        .token
        .as_deref()
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        secrets
            .set_secret(&deid_token_target(), token)
            .map_err(AppCommandErrorDto::from_app_error)?;
    }
    let needs_restart = old_deid.enabled != config.deid.enabled
        || old_deid.base_url != config.deid.base_url
        || old_deid.allow_degraded != config.deid.allow_degraded
        || request.clear_token.unwrap_or(false)
        || request.token.is_some();
    if needs_restart {
        terminate_managed_server();
    }
    deid_breaker_reset();
    AppConfig::update_at_paths(&paths, |stored| {
        stored.deid = config.deid.clone();
    })
    .map_err(AppCommandErrorDto::from_app_error)?;
    Ok(deid_status_from_config(&config, &secrets).await)
}

/// `deid_config_test`：用（可选）未保存的请求覆盖当前配置做连通性测试。
pub(super) async fn deid_config_test_inner(
    request: Option<DeidConfigSetRequestDto>,
) -> Result<DeidConfigTestDto, AppCommandErrorDto> {
    crate::network_policy::require_network_access().map_err(AppCommandErrorDto::from_app_error)?;
    require_app_unlocked().map_err(deid_command_locked)?;
    let mut config = AppConfig::load_default().map_err(AppCommandErrorDto::from_app_error)?;
    if let Some(request) = &request {
        apply_deid_config_request(&mut config.deid, request)
            .map_err(AppCommandErrorDto::from_app_error)?;
    }
    let secrets = AppSecretStore;
    let token = match &request {
        Some(request) if request.clear_token.unwrap_or(false) => None,
        Some(request) => request
            .token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .or_else(|| secrets.get_secret(&deid_token_target()).ok().flatten()),
        None => secrets
            .get_secret(&deid_token_target())
            .map_err(AppCommandErrorDto::from_app_error)?,
    };
    deid_breaker_reset();
    let client =
        DeidClient::from_config(&config.deid, token).map_err(AppCommandErrorDto::from_app_error)?;
    let health = match deid_health_wait_ready(&client, &config.deid).await {
        DeidWaitOutcome::Ready(health) => health,
        DeidWaitOutcome::Timeout {
            last_health,
            last_error,
        } => {
            let health = last_health.as_ref();
            return Ok(DeidConfigTestDto {
                ok: false,
                reachable: health.is_some(),
                warming_up: true,
                npu_active: health.and_then(|health| health.npu_active),
                degraded: health.and_then(|health| health.degraded),
                model_version: health.and_then(|health| health.model_version.clone()),
                policy_version: health.and_then(|health| health.policy_version.clone()),
                protocol_version: health.map(|health| health.protocol_version.clone()),
                detected_entities: 0,
                message: deid_gate_error(&last_error),
            });
        }
    };
    let response = client
        .detect(
            DEID_TEST_SAMPLE,
            &config.deid.categories,
            config
                .deid
                .min_score_parsed()
                .map_err(AppCommandErrorDto::from_app_error)?,
        )
        .await
        .map_err(AppCommandErrorDto::from_app_error)?;
    Ok(DeidConfigTestDto {
        ok: true,
        reachable: true,
        warming_up: false,
        npu_active: health.npu_active.or(response.npu_active),
        degraded: health.degraded,
        model_version: response.model_version.or(health.model_version),
        policy_version: response.policy_version.or(health.policy_version),
        protocol_version: Some(health.protocol_version),
        detected_entities: u32::try_from(response.entities.len()).unwrap_or(u32::MAX),
        message: format!("health ok, detect hit {} entities", response.entities.len()),
    })
}

/// `deid_token_set`：单独写 keyring（不动配置）。
pub(super) fn deid_token_set_inner(
    request: &DeidTokenSetRequestDto,
) -> Result<DeidTokenStatusDto, AppCommandErrorDto> {
    require_app_unlocked().map_err(deid_command_locked)?;
    let token = request.token.trim();
    if token.is_empty() {
        return Err(AppCommandErrorDto::from_app_error(AppError::validation(
            "DEID_TOKEN_EMPTY",
            "deid token must not be empty",
        )));
    }
    AppSecretStore
        .set_secret(&deid_token_target(), token)
        .map_err(AppCommandErrorDto::from_app_error)?;
    Ok(DeidTokenStatusDto { has_token: true })
}

/// `deid_token_clear`：删除 keyring 中的脱敏 token。
pub(super) fn deid_token_clear_inner() -> Result<DeidTokenStatusDto, AppCommandErrorDto> {
    require_app_unlocked().map_err(deid_command_locked)?;
    AppSecretStore
        .delete_secret(&deid_token_target())
        .map_err(AppCommandErrorDto::from_app_error)?;
    Ok(DeidTokenStatusDto { has_token: false })
}

pub(super) async fn deid_status_from_config(
    config: &AppConfig,
    secrets: &impl SecretStore,
) -> DeidConfigStatusDto {
    let mut status = DeidConfigStatusDto {
        enabled: config.deid.enabled,
        base_url: config.deid.base_url.clone(),
        timeout_secs: config.deid.timeout_secs,
        categories: config.deid.categories.clone(),
        min_score: config.deid.min_score.clone(),
        allow_degraded: config.deid.allow_degraded,
        has_token: secrets
            .get_secret(&deid_token_target())
            .ok()
            .flatten()
            .is_some(),
        reachable: None,
        npu_active: None,
        degraded: None,
        model_version: None,
        policy_version: None,
        protocol_version: None,
        error: None,
    };
    if !status.enabled {
        return status;
    }
    let token = secrets.get_secret(&deid_token_target()).ok().flatten();
    let probed = async {
        crate::network_policy::require_network_access()?;
        let client = DeidClient::from_config(&config.deid, token)?;
        client.health().await
    }
    .await;
    match probed {
        Ok(health) => {
            status.reachable = Some(true);
            status.npu_active = health.npu_active;
            status.degraded = health.degraded;
            status.model_version = health.model_version;
            status.policy_version = health.policy_version;
            status.protocol_version = Some(health.protocol_version);
        }
        Err(error) => {
            status.reachable = Some(false);
            status.error = Some(deid_gate_error(&error));
            if let Err(failure) = ensure_deid_server(&config.deid) {
                eprintln!("[deid] 状态探测时托管拉起失败: {}", failure.message);
            }
        }
    }
    status
}

pub(super) fn apply_deid_config_request(
    deid: &mut mailbox_core::DeidConfig,
    request: &DeidConfigSetRequestDto,
) -> AppResult<()> {
    deid.enabled = request.enabled;
    if let Some(base_url) = &request.base_url {
        let trimmed = base_url.trim();
        if trimmed.is_empty() {
            deid.base_url = mailbox_core::DeidConfig::default().base_url;
        } else {
            DeidClient::new(
                trimmed,
                Duration::from_secs(request.timeout_secs.unwrap_or(deid.timeout_secs).max(1)),
                None,
            )?;
            trimmed.clone_into(&mut deid.base_url);
        }
    }
    if let Some(timeout_secs) = request.timeout_secs {
        if timeout_secs == 0 {
            return Err(AppError::validation(
                "DEID_TIMEOUT_INVALID",
                "deid timeout_secs must be greater than 0",
            ));
        }
        deid.timeout_secs = timeout_secs;
    }
    if let Some(categories) = &request.categories {
        deid.categories = categories
            .iter()
            .map(|category| category.trim().to_uppercase())
            .filter(|category| !category.is_empty())
            .collect();
    }
    if let Some(min_score) = &request.min_score {
        min_score.trim().clone_into(&mut deid.min_score);
    }
    if let Some(allow_degraded) = request.allow_degraded {
        deid.allow_degraded = allow_degraded;
    }
    deid.min_score_parsed()?;
    Ok(())
}

fn deid_command_locked(message: String) -> AppCommandErrorDto {
    AppCommandErrorDto::from_app_error(AppError::Auth {
        code: "APP_LOCKED".to_owned(),
        message,
        retryable: false,
    })
}
