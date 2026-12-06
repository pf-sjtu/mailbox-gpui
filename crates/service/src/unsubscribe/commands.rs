use super::*;

// ── 应用命令 ───────────────────────────────────────────────────

/// 启动异步扫描；前端轮询 `unsubscribe_scan_status` 获取进度。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn unsubscribe_scan_start() -> Result<UnsubscribeScanStartDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let (job_id, is_new) = register_unsubscribe_job(true)?;
    if is_new {
        crate::platform::spawn_blocking(move || match run_unsubscribe_scan(job_id) {
            Ok(result) => complete_job(job_id, result),
            Err(error) => fail_job(job_id, error),
        });
    }
    Ok(UnsubscribeScanStartDto {
        job_id: job_id.to_string(),
    })
}

/// 兼容旧同步调用：内部仍走同一扫描逻辑（无进度）。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn unsubscribe_scan() -> Result<UnsubscribeScanResultDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let (job_id, _) = register_unsubscribe_job(false)?;
    let result = crate::platform::spawn_blocking(move || run_unsubscribe_scan(job_id))
        .await
        .map_err(|error| error.to_string())
        .and_then(|result| result);
    match &result {
        Ok(value) => complete_job(job_id, value.clone()),
        Err(error) => fail_job(job_id, error.clone()),
    }
    result
}

/// 读取退订扫描状态。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn unsubscribe_scan_status(
    request: UnsubscribeScanStatusRequestDto,
) -> Result<UnsubscribeScanStatusDto, String> {
    require_app_unlocked()?;
    let job_id = Uuid::parse_str(&request.job_id).map_err(|e| e.to_string())?;
    let jobs = unsub_jobs()
        .lock()
        .map_err(|_| "UNSUB_JOB_STATE_POISONED".to_owned())?;
    let rec = jobs
        .get(&job_id)
        .ok_or_else(|| format!("UNSUB_JOB_NOT_FOUND: {job_id}"))?;
    Ok(rec.snapshot(job_id))
}

/// 读取最近一次退订扫描的记录。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn unsubscribe_scan_latest() -> Result<Option<UnsubscribeScanStatusDto>, String> {
    require_app_unlocked()?;
    latest_unsubscribe_snapshot()
}

/// 取消退订扫描。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn unsubscribe_scan_cancel(request: UnsubscribeScanStatusRequestDto) -> Result<bool, String> {
    require_app_unlocked()?;
    let job_id = Uuid::parse_str(&request.job_id).map_err(|error| error.to_string())?;
    cancel_unsubscribe_job(job_id)
}

/// 读取退订排除关键词。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn unsubscribe_exclude_keywords_get() -> Result<UnsubscribeExcludeKeywordsDto, String> {
    let config = AppConfig::load_default().map_err(|e| e.to_string())?;
    Ok(UnsubscribeExcludeKeywordsDto {
        keywords: config.unsubscribe.exclude_keywords,
    })
}

/// 设置退订排除关键词。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn unsubscribe_exclude_keywords_set(
    request: UnsubscribeExcludeKeywordsSetDto,
) -> Result<UnsubscribeExcludeKeywordsDto, String> {
    let paths = AppPaths::default_paths().map_err(|e| e.to_string())?;
    let keywords = normalize_exclude_keywords(&request.keywords);
    AppConfig::update_at_paths(&paths, |config| {
        config.unsubscribe.exclude_keywords.clone_from(&keywords);
    })
    .map_err(|e| e.to_string())?;
    Ok(UnsubscribeExcludeKeywordsDto { keywords })
}
