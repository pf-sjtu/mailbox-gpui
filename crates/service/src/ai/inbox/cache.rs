use super::*;
use chrono::{Days, TimeZone};
use sha2::{Digest as _, Sha256};
use std::sync::Mutex;

static PRIVATE_SUMMARY: Mutex<Option<InboxSummaryReport>> = Mutex::new(None);

pub(crate) fn summary_configuration_hash(config: &AppConfig) -> Result<String, String> {
    const CACHE_VERSION: u32 = 1;
    let bytes = serde_json::to_vec(&(CACHE_VERSION, &config.llm, &config.deid))
        .map_err(|error| error.to_string())?;
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = std::fmt::Write::write_fmt(&mut hash, format_args!("{byte:02x}"));
    }
    Ok(hash)
}

pub(crate) fn summary_account_ids(store: &MailboxStore) -> mailbox_core::AppResult<Vec<Uuid>> {
    let mut ids: Vec<_> = store
        .list_accounts()?
        .into_iter()
        .map(|account| account.id)
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

pub(crate) fn summary_scope_is_current(
    scope: &InboxSummaryScope,
    config: &AppConfig,
    store: &MailboxStore,
) -> Result<bool, String> {
    Ok(config.llm.enabled
        && scope.configuration_sha256 == summary_configuration_hash(config)?
        && scope.account_ids == summary_account_ids(store).map_err(|error| error.to_string())?)
}

pub(crate) fn validate_completed_summary(
    paths: &AppPaths,
    report: &InboxSummaryReport,
) -> Result<(), String> {
    let config = AppConfig::load_from_paths(paths).map_err(|error| error.to_string())?;
    let store =
        MailboxStore::open_app_database_read_only(paths).map_err(|error| error.to_string())?;
    match &report.meta.cache_scope {
        Some(scope) if summary_scope_is_current(scope, &config, &store)? => Ok(()),
        _ => Err("AI_JOB_CONTEXT_EXPIRED".into()),
    }
}

pub(crate) fn inbox_summary_cache_path(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join(INBOX_SUMMARY_CACHE_FILE)
}

pub(crate) fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// 本地日历日界减七天，按目标日期的时区偏移计算。
pub(crate) fn default_week_start_epoch(now: i64) -> i64 {
    week_start_at(now, &chrono::Local).unwrap_or_else(|| (now.div_euclid(86_400) - 7) * 86_400)
}

fn week_start_at(now: i64, tz: &impl TimeZone) -> Option<i64> {
    let date = tz
        .timestamp_opt(now, 0)
        .single()?
        .date_naive()
        .checked_sub_days(Days::new(7))?;
    let midnight = date.and_hms_opt(0, 0, 0)?;
    // 个别时区在午夜切换，取该日期实际可用的首分钟。
    (0..24 * 60).find_map(|minutes| {
        let local = midnight.checked_add_signed(chrono::TimeDelta::minutes(minutes))?;
        tz.from_local_datetime(&local)
            .earliest()
            .map(|dt| dt.timestamp())
    })
}

pub(crate) fn remove_legacy_inbox_summary_cache(paths: &AppPaths) -> Result<(), String> {
    match fs::remove_file(inbox_summary_cache_path(paths)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("INBOX_CACHE_REMOVE_FAILED: {error}")),
    }
}

fn summary_cache_is_private(paths: &AppPaths) -> Result<bool, String> {
    let config = AppConfig::load_from_paths(paths).map_err(|error| error.to_string())?;
    Ok(config.app_lock.enabled || config.database_encryption.enabled)
}

pub(crate) fn load_inbox_summary_cache(
    paths: &AppPaths,
) -> Result<Option<InboxSummaryReport>, String> {
    if summary_cache_is_private(paths)? {
        remove_legacy_inbox_summary_cache(paths)?;
        return PRIVATE_SUMMARY
            .lock()
            .map(|cache| cache.clone())
            .map_err(|error| error.to_string());
    }
    let path = inbox_summary_cache_path(paths);
    Ok(fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

pub(crate) fn save_inbox_summary_cache(
    paths: &AppPaths,
    report: &InboxSummaryReport,
) -> Result<(), String> {
    if summary_cache_is_private(paths)? {
        remove_legacy_inbox_summary_cache(paths)?;
        *PRIVATE_SUMMARY.lock().map_err(|error| error.to_string())? = Some(report.clone());
        return Ok(());
    }
    if let Ok(mut cache) = PRIVATE_SUMMARY.lock() {
        *cache = None;
    }
    paths
        .ensure_config_dir()
        .map_err(|error| error.to_string())?;
    let path = inbox_summary_cache_path(paths);
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(report).map_err(|error| error.to_string())?;
    let result = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, &path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_days_ago_uses_local_midnight_across_utc_boundary() {
        let tz = chrono::FixedOffset::east_opt(8 * 3_600).unwrap();
        let now = tz
            .with_ymd_and_hms(2026, 11, 20, 0, 15, 0)
            .single()
            .unwrap();
        let expected = tz.with_ymd_and_hms(2026, 11, 13, 0, 0, 0).single().unwrap();
        assert_eq!(
            week_start_at(now.timestamp(), &tz),
            Some(expected.timestamp())
        );
    }

    #[test]
    fn seven_days_ago_uses_local_date_west_of_utc() {
        let tz = chrono::FixedOffset::west_opt(8 * 3_600).unwrap();
        let now = tz
            .with_ymd_and_hms(2026, 11, 20, 23, 59, 0)
            .single()
            .unwrap();
        let expected = tz.with_ymd_and_hms(2026, 11, 13, 0, 0, 0).single().unwrap();
        assert_eq!(
            week_start_at(now.timestamp(), &tz),
            Some(expected.timestamp())
        );
    }

    #[test]
    fn model_and_deid_config_changes_invalidate_cached_summaries() {
        let mut config = AppConfig::default();
        let first = summary_configuration_hash(&config).unwrap();
        config.llm.model = Some("model-v2".into());
        let second = summary_configuration_hash(&config).unwrap();
        config.deid.enabled = !config.deid.enabled;
        assert_ne!(first, second);
        assert_ne!(second, summary_configuration_hash(&config).unwrap());
    }
}
