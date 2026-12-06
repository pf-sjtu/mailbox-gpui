#![allow(clippy::wildcard_imports)]
use super::*;

pub(super) const DEID_WARMUP_BUDGET: Duration = Duration::from_mins(5);
pub(super) const DEID_WARMUP_POLL: Duration = Duration::from_secs(2);
const DEID_RULES_VERSION: &str = "rules2";
const DEID_MERGE_VERSION: &str = "merge1";

/// 脱敏就绪等待结果：就绪、或超时（附最后观测到的健康与错误供 DTO/错误映射）。
pub(super) enum DeidWaitOutcome {
    Ready(deid::DeidHealth),
    Timeout {
        last_health: Option<deid::DeidHealth>,
        last_error: AppError,
    },
}

/// 从指定 `models/manifest.json` 离线计算 `expected_policy`（与服务端 `policy_version` 口径一致）。
pub(crate) fn offline_policy_from_manifest_path(manifest_path: &std::path::Path) -> Option<String> {
    let raw = std::fs::read(manifest_path).ok()?;
    offline_policy_from_manifest(&raw)
}

fn offline_policy_from_manifest(raw: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let model_version = json
        .get("model_version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("none");
    Some(format!(
        "{DEID_RULES_VERSION}+{model_version}+{DEID_MERGE_VERSION}"
    ))
}

/// 离线探测 `<deid_dir>/models/manifest.json` 构造 `expected_policy`，避免仅命中缓存时提前拉起子进程。
pub(crate) fn offline_expected_policy(deid: &mailbox_core::DeidConfig) -> Option<String> {
    offline_expected_policy_for_executable(deid, std::env::current_exe().ok().as_deref())
}

pub(super) fn offline_expected_policy_for_executable(
    deid: &mailbox_core::DeidConfig,
    executable: Option<&std::path::Path>,
) -> Option<String> {
    if let Some(path) = deid
        .server_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Some(dir) = std::path::Path::new(path).parent()
    {
        return offline_policy_from_manifest_path(&dir.join("models").join("manifest.json"));
    }
    let executable = executable?;
    #[cfg(windows)]
    if let Some(manifest) = super::portable::model_manifest(executable).ok()? {
        return offline_policy_from_manifest(&manifest);
    }
    let exe_dir = executable.parent()?;
    [exe_dir.join("deid"), exe_dir.to_owned()]
        .into_iter()
        .find_map(|path| {
            offline_policy_from_manifest_path(&path.join("models").join("manifest.json"))
        })
}

pub(super) async fn deid_health_wait_ready(
    client: &DeidClient,
    deid: &mailbox_core::DeidConfig,
) -> DeidWaitOutcome {
    deid_health_wait_within(client, deid, DEID_WARMUP_BUDGET, DEID_WARMUP_POLL).await
}

/// `deid_health_wait_ready` 的参数化版本（测试可缩短预算/轮询间隔）。
pub(super) async fn deid_health_wait_within(
    client: &DeidClient,
    deid: &mailbox_core::DeidConfig,
    budget: Duration,
    poll: Duration,
) -> DeidWaitOutcome {
    let deadline = std::time::Instant::now() + budget;
    let mut last_health: Option<deid::DeidHealth> = None;
    let mut last_error: Option<AppError>;
    let mut last_ensure: Option<String> = None;
    let mut hard_fail_since: Option<std::time::Instant> = None;
    loop {
        if let Some(detail) = managed_proc::poll_managed_child_exit() {
            let error = AppError::deid_unavailable(format!(
                "deid-server 启动后退出（{detail}）；最近日志: {}",
                managed_proc::managed_log_tail()
            ));
            note_deid_failure(&deid.base_url, error.clone());
            return DeidWaitOutcome::Timeout {
                last_health,
                last_error: error,
            };
        }
        match client.health().await {
            Ok(health) => {
                match reject_degraded(health.npu_active, health.degraded, deid.allow_degraded) {
                    Ok(()) => {
                        note_deid_ready(&deid.base_url);
                        return DeidWaitOutcome::Ready(health);
                    }
                    Err(error) => {
                        maybe_restart_degraded_managed();
                        last_health = Some(health);
                        last_error = Some(error);
                    }
                }
            }
            Err(error) => {
                last_error = Some(error);
                match ensure_deid_server(deid) {
                    Ok(()) => {}
                    Err(failure) => {
                        if failure.permanent {
                            let since =
                                *hard_fail_since.get_or_insert_with(std::time::Instant::now);
                            if since.elapsed() >= DEID_HARD_FAIL_GRACE {
                                let error = AppError::Network {
                                    code: failure.code.to_owned(),
                                    message: format!(
                                        "{}；托管拉起不可恢复，详情请见 {}",
                                        failure.message,
                                        managed_proc::managed_log_hint()
                                    ),
                                    retryable: true,
                                };
                                note_deid_failure(&deid.base_url, error.clone());
                                return DeidWaitOutcome::Timeout {
                                    last_health,
                                    last_error: error,
                                };
                            }
                        }
                        last_ensure = Some(failure.message);
                    }
                }
            }
        }
        if std::time::Instant::now() >= deadline {
            let base = if let Some(health) = &last_health {
                AppError::deid_warming_up(format!(
                    "deid service still not ready after {}s (npu_active={:?}, degraded={:?})",
                    budget.as_secs(),
                    health.npu_active,
                    health.degraded
                ))
            } else {
                last_error.unwrap_or_else(|| AppError::deid_unavailable("deid service not ready"))
            };
            let error = match &last_ensure {
                Some(ensure) => enrich_app_error(base, &format!("托管拉起: {ensure}")),
                None => base,
            };
            note_deid_failure(&deid.base_url, error.clone());
            return DeidWaitOutcome::Timeout {
                last_health,
                last_error: error,
            };
        }
        tokio::time::sleep(poll).await;
    }
}

/// enabled 时任一步失败 → `DEID_*` 结构化错误（fail-closed）。
#[cfg(test)]
pub(crate) async fn deid_session_begin(
    config: &AppConfig,
    db: DbService,
    token: Option<String>,
) -> AppResult<DeidSession> {
    deid_session_begin_within(config, db, token, DEID_WARMUP_BUDGET, DEID_WARMUP_POLL).await
}

/// `deid_session_begin` 的参数化版本（测试可缩短预热预算）。
#[cfg(test)]
pub(super) async fn deid_session_begin_within(
    config: &AppConfig,
    db: DbService,
    token: Option<String>,
    budget: Duration,
    poll: Duration,
) -> AppResult<DeidSession> {
    if !config.deid.enabled {
        return Ok(DeidSession::passthrough());
    }
    crate::network_policy::require_network_access()?;
    if let Some(error) = deid_breaker_reject(&config.deid.base_url) {
        return Err(error);
    }
    let client = DeidClient::from_config(&config.deid, token.clone())?;
    let health = match deid_health_wait_within(&client, &config.deid, budget, poll).await {
        DeidWaitOutcome::Ready(health) => health,
        DeidWaitOutcome::Timeout { last_error, .. } => return Err(last_error),
    };
    Ok(DeidSession {
        pipeline: None,
        model_lock_epoch: crate::model_lock_epoch(),
        enabled: true,
        client: Some(client),
        deid_cfg: config.deid.clone(),
        lazy_token: token,
        db: Some(db),
        categories: config.deid.categories.clone(),
        min_score: config.deid.min_score_parsed()?,
        allow_degraded: config.deid.allow_degraded,
        policy_version: health.policy_version.clone().unwrap_or_default(),
        model_version: health.model_version.clone().unwrap_or_default(),
        allowed: HashSet::new(),
        originals: HashMap::new(),
    })
}

/// 构造懒初始化脱敏会话：不提前连接或拉起 `deid-server`，先以离线 manifest 校验档案命中。
pub(crate) fn deid_session_lazy(
    config: &AppConfig,
    db: DbService,
    token: Option<String>,
    expected_policy: Option<String>,
) -> AppResult<DeidSession> {
    if !config.deid.enabled {
        return Ok(DeidSession::passthrough());
    }
    Ok(DeidSession {
        pipeline: None,
        model_lock_epoch: crate::model_lock_epoch(),
        enabled: true,
        client: None,
        deid_cfg: config.deid.clone(),
        lazy_token: token,
        db: Some(db),
        categories: config.deid.categories.clone(),
        min_score: config.deid.min_score_parsed()?,
        allow_degraded: config.deid.allow_degraded,
        policy_version: expected_policy.unwrap_or_default(),
        model_version: String::new(),
        allowed: HashSet::new(),
        originals: HashMap::new(),
    })
}

/// 按需真正连接/拉起 `deid-server` 并等待健康门禁（严格 fail-closed）。
async fn ensure_session_ready(session: &mut DeidSession) -> AppResult<()> {
    ensure_session_ready_within(session, DEID_WARMUP_BUDGET, DEID_WARMUP_POLL).await
}

pub(super) async fn ensure_session_ready_within(
    session: &mut DeidSession,
    budget: Duration,
    poll: Duration,
) -> AppResult<()> {
    crate::network_policy::require_network_access()?;
    if session.client.is_some() {
        return Ok(());
    }
    if let Some(error) = deid_breaker_reject(&session.deid_cfg.base_url) {
        return Err(error);
    }
    let client = DeidClient::from_config(&session.deid_cfg, session.lazy_token.clone())?;
    let health = match deid_health_wait_within(&client, &session.deid_cfg, budget, poll).await {
        DeidWaitOutcome::Ready(health) => health,
        DeidWaitOutcome::Timeout { last_error, .. } => return Err(last_error),
    };
    session.client = Some(client);
    session.policy_version = health.policy_version.clone().unwrap_or_default();
    session.model_version = health.model_version.clone().unwrap_or_default();
    Ok(())
}

/// 任务级脱敏会话便捷构造：优先采用离线 manifest + 懒启动策略，仅在缓存未命中时拉起子进程。
#[allow(clippy::unused_async)]
pub(crate) async fn deid_session_for_ai_task(config: &AppConfig) -> Result<DeidSession, String> {
    let epoch = crate::model_lock_epoch();
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let token = if config.deid.enabled {
        deid_token_read(&AppSecretStore).map_err(|error| deid_gate_error(&error))?
    } else {
        None
    };
    let expected_policy = if config.deid.enabled {
        offline_expected_policy(&config.deid)
    } else {
        None
    };
    let mut session = deid_session_lazy(config, db.clone(), token, expected_policy)
        .map_err(|error| deid_gate_error(&error))?;
    session.model_lock_epoch = epoch;
    Ok(session)
}

pub(crate) async fn measured_deid_session(
    config: &AppConfig,
    pipeline: Pipeline,
) -> Result<DeidSession, String> {
    let mut session = deid_session_for_ai_task(config).await?;
    session.pipeline = Some(pipeline);
    Ok(session)
}

/// 把 `text` 脱敏为可发往 LLM 的占位符文本。
///
/// `Message` scope 先查 `(message_id, sha256(text))` 档案，命中且 `policy_version`
/// 一致时纯本地渲染（不启动托管子进程也不调 HTTP）；未命中再按需拉起托管服务（fail-closed）。
pub(crate) async fn prepare_ai_text(
    session: &mut DeidSession,
    subject: DeidSubject,
    text: &str,
) -> AppResult<String> {
    if !session.enabled {
        return Ok(text.to_owned());
    }
    let db = session.db.clone().ok_or_else(|| AppError::Internal {
        code: "DEID_SESSION_INACTIVE".to_owned(),
        message: "deid session has no db".to_owned(),
        retryable: false,
    })?;
    let message_key = match subject {
        DeidSubject::Message { message_id } => Some(message_id.to_string()),
        DeidSubject::Adhoc => None,
    };
    let input_hash = message_key.as_ref().map(|_| {
        let timer = session.measure(Phase::HashInput);
        let hash = sha256_hex(text);
        timer.finish();
        hash
    });

    // 1) 离线/已有策略档案缓存命中：零子进程、零 HTTP，本地渲染直接返回。
    let prev_policy = session.policy_version.clone();
    if let (Some(message_id), Some(hash)) = (&message_key, &input_hash)
        && !prev_policy.is_empty()
        && let Some(redacted) =
            try_render_from_archive(session, &db, message_id, hash, &prev_policy, text).await?
    {
        return Ok(redacted);
    }

    // 2) 未命中 / Adhoc / 离线清单缺失：按需拉起或连接托管 deid-server（严格 fail-closed）。
    let timer = session.measure(Phase::DetectorReady);
    ensure_session_ready(session).await?;
    timer.finish();
    if let (Some(message_id), Some(hash)) = (&message_key, &input_hash)
        && !session.policy_version.is_empty()
        && session.policy_version != prev_policy
        && let Some(redacted) = try_render_from_archive(
            session,
            &db,
            message_id,
            hash,
            &session.policy_version.clone(),
            text,
        )
        .await?
    {
        return Ok(redacted);
    }

    detect_persist_render(session, &db, message_key, input_hash, text).await
}

async fn try_render_from_archive(
    session: &mut DeidSession,
    db: &DbService,
    message_id: &str,
    hash: &str,
    expected_policy: &str,
    text: &str,
) -> AppResult<Option<String>> {
    let timer = session.measure(Phase::ArchiveLookup);
    let mid = message_id.to_owned();
    let h = hash.to_owned();
    let policy = expected_policy.to_owned();
    let hit = db
        .read(move |store| load_archive(store, &mid, &h, &policy))
        .await?;
    timer.finish();
    Ok(hit.and_then(|archived| {
        let timer = session.measure(Phase::ArchiveReuse);
        let rendered = render_archived(session, text, &archived)?;
        timer.finish();
        Some(rendered)
    }))
}
