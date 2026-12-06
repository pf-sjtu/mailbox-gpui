// system/app_lock 子领域的 helper 函数，从 system.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;
use mailbox_core::AppResult;

/// 获取/初始化全局 app 锁定状态（所有模块通过 `use super::*` 共享）。
pub(crate) fn app_lock_state() -> &'static Mutex<AppLockRuntimeState> {
    APP_LOCK_STATE.get_or_init(|| Mutex::new(AppLockRuntimeState::default()))
}

pub(crate) fn require_app_unlocked_with(
    config: &AppConfig,
    state: &mut AppLockRuntimeState,
    now_epoch_secs: i64,
) -> Result<(), String> {
    if !config.app_lock.enabled {
        return Ok(());
    }
    if !state.locked && state.last_activity_epoch_secs.is_none() {
        state.locked = true;
        state.model_lock_epoch = state.model_lock_epoch.wrapping_add(1);
        crate::sync_commands::body_cache::clear_native_body_cache();
    }
    apply_app_auto_lock(&config.app_lock, state, now_epoch_secs);
    if state.locked {
        return Err("APP_LOCKED: unlock the application before accessing mailbox data".to_owned());
    }
    Ok(())
}

pub(crate) fn require_app_unlocked() -> Result<(), String> {
    let paths = AppPaths::default_paths().map_err(|error| format!("APP_LOCKED: {error}"))?;
    require_app_unlocked_at(&paths)
}

pub(crate) fn require_app_unlocked_at(paths: &AppPaths) -> Result<(), String> {
    let config = AppConfig::load_from_paths(paths)
        .map_err(|error| format!("APP_LOCKED: unable to load app lock configuration: {error}"))?;
    let now = current_epoch_secs()
        .map_err(|error| format!("APP_LOCKED: unable to read current time: {error}"))?;
    let mut state = app_lock_state()
        .lock()
        .map_err(|_| "APP_LOCKED: app lock state is unavailable".to_owned())?;
    require_app_unlocked_with(&config, &mut state, now)
}

/// 锁定（含 fail-closed）时后台不得开库、回放 outbox、弹含邮件内容的 Toast。
pub(crate) fn app_lock_blocks_background_work() -> bool {
    require_app_unlocked().is_err()
}

/// 捕获任务开始时的锁代次。无法读取状态的任务不得外发。
pub(crate) fn model_lock_epoch() -> Option<u64> {
    app_lock_state()
        .lock()
        .ok()
        .map(|state| state.model_lock_epoch)
}

pub(crate) fn check_model_dispatch(epoch: Option<u64>) -> AppResult<()> {
    crate::network_policy::require_network_access()?;
    let denied = || AppError::validation("APP_LOCKED", "应用已锁定或任务因锁定失效，请解锁后重试");
    require_app_unlocked().map_err(|_| denied())?;
    if epoch.is_none() || epoch != model_lock_epoch() {
        return Err(denied());
    }
    Ok(())
}

pub(crate) fn app_lock_passphrase_target() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::AppLock)
}

pub(crate) fn app_lock_status_from_config(
    config: &AppConfig,
    secrets: &impl SecretStore,
    state: &mut AppLockRuntimeState,
    now_epoch_secs: i64,
) -> Result<AppLockStatusDto, String> {
    // 进程内状态默认未锁定；启用应用锁后重启时 last_activity 为空，必须 fail-closed。
    if config.app_lock.enabled && !state.locked && state.last_activity_epoch_secs.is_none() {
        state.locked = true;
        state.model_lock_epoch = state.model_lock_epoch.wrapping_add(1);
        crate::sync_commands::body_cache::clear_native_body_cache();
    }
    apply_app_auto_lock(&config.app_lock, state, now_epoch_secs);
    Ok(AppLockStatusDto {
        enabled: config.app_lock.enabled,
        locked: config.app_lock.enabled && state.locked,
        passphrase_configured: secrets
            .get_secret(&app_lock_passphrase_target())
            .map_err(|error| error.to_string())?
            .is_some(),
        auto_lock_timeout_secs: config.app_lock.auto_lock_timeout_secs,
        failed_attempts: state.failed_attempts,
        max_failed_attempts: config.app_lock.max_failed_attempts,
    })
}

pub(crate) fn update_app_lock_config(
    config: &mut AppConfig,
    secrets: &impl SecretStore,
    state: &mut AppLockRuntimeState,
    request: AppLockSetRequestDto,
    now_epoch_secs: i64,
) -> Result<AppLockStatusDto, String> {
    let AppLockSetRequestDto {
        enabled,
        passphrase,
        auto_lock_timeout_secs,
        max_failed_attempts,
    } = request;
    if enabled && config.app_lock.enabled && passphrase.is_none() {
        require_app_unlocked_with(config, state, now_epoch_secs)?;
        if secrets
            .get_secret(&app_lock_passphrase_target())
            .map_err(|error| error.to_string())?
            .is_none()
        {
            return Err("APP_LOCK_PASSPHRASE_MISSING".to_owned());
        }
        config.app_lock.auto_lock_timeout_secs = auto_lock_timeout_secs;
        if let Some(max) = max_failed_attempts {
            config.app_lock.max_failed_attempts = max.max(1);
        }
        return app_lock_status_from_config(config, secrets, state, now_epoch_secs);
    }
    if enabled {
        let passphrase = passphrase
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                "EMPTY_APP_LOCK_PASSPHRASE: app lock passphrase is required".to_owned()
            })?;
        secrets
            .set_secret(&app_lock_passphrase_target(), passphrase)
            .map_err(|error| error.to_string())?;
        config.app_lock.enabled = true;
        config.app_lock.auto_lock_timeout_secs = auto_lock_timeout_secs;
        config.app_lock.max_failed_attempts = max_failed_attempts.unwrap_or(5).max(1);
        state.locked = true;
        on_app_locked(state);
        state.failed_attempts = 0;
        state.last_activity_epoch_secs = Some(now_epoch_secs);
    } else {
        let passphrase = passphrase
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                "EMPTY_APP_LOCK_PASSPHRASE: current passphrase is required to disable".to_owned()
            })?;
        let stored = secrets
            .get_secret(&app_lock_passphrase_target())
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "APP_LOCK_PASSPHRASE_MISSING".to_owned())?;
        if stored != passphrase {
            state.failed_attempts = state.failed_attempts.saturating_add(1);
            if state.failed_attempts >= config.app_lock.max_failed_attempts.max(1) {
                return Err("APP_LOCK_MAX_ATTEMPTS: too many failed unlock attempts".to_owned());
            }
            return Err(
                "APP_LOCK_PASSPHRASE_MISMATCH: current passphrase does not match".to_owned(),
            );
        }
        secrets
            .delete_secret(&app_lock_passphrase_target())
            .map_err(|error| error.to_string())?;
        config.app_lock.enabled = false;
        config.app_lock.auto_lock_timeout_secs = None;
        config.app_lock.max_failed_attempts = 5;
        *state = AppLockRuntimeState {
            model_lock_epoch: state.model_lock_epoch,
            ..AppLockRuntimeState::default()
        };
    }
    app_lock_status_from_config(config, secrets, state, now_epoch_secs)
}

pub(crate) fn verify_app_lock_passphrase(
    config: &AppConfig,
    secrets: &impl SecretStore,
    state: &mut AppLockRuntimeState,
    passphrase: &str,
    now_epoch_secs: i64,
) -> Result<AppLockStatusDto, String> {
    if !config.app_lock.enabled {
        state.locked = false;
        return app_lock_status_from_config(config, secrets, state, now_epoch_secs);
    }
    let stored = secrets
        .get_secret(&app_lock_passphrase_target())
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "APP_LOCK_PASSPHRASE_MISSING".to_owned())?;
    if stored == passphrase {
        state.locked = false;
        state.failed_attempts = 0;
        state.last_activity_epoch_secs = Some(now_epoch_secs);
    } else {
        state.locked = true;
        state.failed_attempts = state.failed_attempts.saturating_add(1);
        if state.failed_attempts >= config.app_lock.max_failed_attempts.max(1) {
            return Err("APP_LOCK_MAX_ATTEMPTS: too many failed unlock attempts".to_owned());
        }
    }
    app_lock_status_from_config(config, secrets, state, now_epoch_secs)
}

pub(crate) fn apply_app_auto_lock(
    config: &mailbox_core::AppLockConfig,
    state: &mut AppLockRuntimeState,
    now_epoch_secs: i64,
) {
    if !config.enabled || state.locked {
        return;
    }
    let Some(timeout_secs) = config.auto_lock_timeout_secs.filter(|value| *value > 0) else {
        return;
    };
    let Some(last_activity) = state.last_activity_epoch_secs else {
        return;
    };
    if now_epoch_secs.saturating_sub(last_activity)
        >= i64::try_from(timeout_secs).unwrap_or(i64::MAX)
    {
        state.locked = true;
        on_app_locked(state);
    }
}

/// 停止 IDLE 和托管脱敏服务，回收无待保全编辑的隐藏主窗。
pub(crate) fn on_app_locked(state: &mut AppLockRuntimeState) {
    state.model_lock_epoch = state.model_lock_epoch.wrapping_add(1);
    crate::sync_commands::body_cache::clear_native_body_cache();
    crate::message::compose_attachment::cancel_incomplete_on_lock();
    crate::read_cancellation::cancel_all_requests();
    crate::unsubscribe::cancel_unsubscribe_on_lock();
    crate::runtime::idle::stop_all();
    crate::ai::clear_inbox_summary_retry();
    crate::ai::deid::terminate_managed_server();
    crate::tray::on_app_locked_if_initialized();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_app_unlocked_allows_disabled_lock() {
        let config = AppConfig::default();
        let mut state = AppLockRuntimeState::default();
        assert!(require_app_unlocked_with(&config, &mut state, 1).is_ok());
    }

    #[test]
    fn require_app_unlocked_rejects_locked_state() {
        let mut config = AppConfig::default();
        config.app_lock.enabled = true;
        let mut state = AppLockRuntimeState {
            locked: true,
            ..AppLockRuntimeState::default()
        };
        let error = require_app_unlocked_with(&config, &mut state, 1).unwrap_err();
        assert!(error.contains("APP_LOCKED"));
    }

    #[test]
    fn background_work_predicate_matches_require_unlocked() {
        let mut config = AppConfig::default();
        config.app_lock.enabled = true;
        let mut unlocked = AppLockRuntimeState {
            locked: false,
            last_activity_epoch_secs: Some(1),
            ..AppLockRuntimeState::default()
        };
        let mut locked = AppLockRuntimeState {
            locked: true,
            last_activity_epoch_secs: Some(1),
            ..AppLockRuntimeState::default()
        };
        assert!(require_app_unlocked_with(&config, &mut unlocked, 1).is_ok());
        assert!(require_app_unlocked_with(&config, &mut locked, 1).is_err());
    }
}
