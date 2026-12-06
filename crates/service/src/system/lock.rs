use super::*;

pub(crate) static APP_LOCK_STATE: OnceLock<Mutex<AppLockRuntimeState>> = OnceLock::new();

/// 读取应用锁状态。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn app_lock_status() -> Result<AppLockStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let mut state = app_lock_state()
        .lock()
        .map_err(|_| "APP_LOCK_STATE_POISONED".to_owned())?;
    let now = current_epoch_secs().map_err(|error| error.to_string())?;
    app_lock_status_from_config(&config, &secrets, &mut state, now)
}

/// 设置应用锁。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn app_lock_set(request: AppLockSetRequestDto) -> Result<AppLockStatusDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    if request.enabled && request.passphrase.is_some() {
        crate::ai::remove_legacy_inbox_summary_cache(&paths)?;
    }
    let mut config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let mut state = app_lock_state()
        .lock()
        .map_err(|_| "APP_LOCK_STATE_POISONED".to_owned())?;
    let status = update_app_lock_config(
        &mut config,
        &secrets,
        &mut state,
        request,
        current_epoch_secs().map_err(|error| error.to_string())?,
    )?;
    AppConfig::update_at_paths(&paths, |stored| {
        stored.app_lock = config.app_lock.clone();
    })
    .map_err(|error| error.to_string())?;
    Ok(status)
}

/// 解锁应用锁。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn app_lock_unlock(request: AppLockUnlockRequestDto) -> Result<AppLockStatusDto, String> {
    let AppLockUnlockRequestDto { passphrase } = request;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let mut state = app_lock_state()
        .lock()
        .map_err(|_| "APP_LOCK_STATE_POISONED".to_owned())?;
    let previously_locked = state.locked;
    let status = verify_app_lock_passphrase(
        &config,
        &secrets,
        &mut state,
        &passphrase,
        current_epoch_secs().map_err(|error| error.to_string())?,
    );
    if !previously_locked && state.locked {
        on_app_locked(&mut state);
    }
    let status = status?;
    drop(state);
    if config.app_lock.enabled && !status.locked {
        resume_after_unlock(
            crate::runtime::is_observation_mode(),
            crate::runtime::wake_periodic_loop,
            || {
                crate::message::wake_snooze_worker();
                std::thread::spawn(|| {
                    if let Err(error) = heal_encoded_subjects() {
                        eprintln!("[unlock] heal_encoded_subjects failed: {error}");
                    }
                    if let Err(error) = crate::system::heal_missing_dates() {
                        eprintln!("[unlock] heal_missing_dates failed: {error}");
                    }
                    if let Err(error) = crate::replay_pending_account_deletes() {
                        eprintln!("[unlock] replay_pending_account_deletes failed: {error}");
                    }
                    if let Err(error) = reindex_missing_search_index() {
                        eprintln!("[unlock] reindex_missing_search_index failed: {error}");
                    }
                });
            },
        );
    }
    Ok(status)
}

fn resume_after_unlock(
    observation: bool,
    wake_scheduler: impl FnOnce(),
    maintenance: impl FnOnce(),
) {
    wake_scheduler();
    if !observation {
        maintenance();
    }
}

#[test]
fn unlock_wakes_inbound_and_keeps_observation_maintenance_paused() {
    let mut inbound_wakes = 0;
    let mut maintenance_runs = 0;
    resume_after_unlock(true, || inbound_wakes += 1, || maintenance_runs += 1);
    assert_eq!((inbound_wakes, maintenance_runs), (1, 0));
    resume_after_unlock(false, || inbound_wakes += 1, || maintenance_runs += 1);
    assert_eq!((inbound_wakes, maintenance_runs), (2, 1));
}

/// 锁定应用锁。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn app_lock_lock() -> Result<AppLockStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let mut state = app_lock_state()
        .lock()
        .map_err(|_| "APP_LOCK_STATE_POISONED".to_owned())?;
    state.locked = config.app_lock.enabled;
    if state.locked {
        on_app_locked(&mut state);
    }
    let now = current_epoch_secs().map_err(|error| error.to_string())?;
    app_lock_status_from_config(&config, &secrets, &mut state, now)
}

/// 记录活动以更新自动锁定时间。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn app_lock_record_activity() -> Result<AppLockStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    let mut state = app_lock_state()
        .lock()
        .map_err(|_| "APP_LOCK_STATE_POISONED".to_owned())?;
    let now = current_epoch_secs().map_err(|error| error.to_string())?;
    if config.app_lock.enabled && !state.locked {
        state.last_activity_epoch_secs = Some(now);
    }
    app_lock_status_from_config(&config, &secrets, &mut state, now)
}
