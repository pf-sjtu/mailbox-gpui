//! 本地存储维护：junk/trash 过期清理、orphan blob GC、WAL checkpoint。

use mailbox_core::{AppConfig, AppPaths};
use mailbox_storage::{BlobStore, MailboxStore};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use crate::read_cancellation::{ReadCancellation, ReadRequest};
use crate::runtime::worker_telemetry::{self, Round, Wake, Worker};
use crate::{protocol_enqueues_message_server_ops, should_enqueue_message_server_ops};
use uuid::Uuid;

mod database;
#[cfg(test)]
mod tests;

const STARTUP_DELAY: Duration = Duration::from_secs(20);
const MAINTENANCE_INTERVAL: Duration = Duration::from_hours(24);
const ACTIVE_SCAN_STEP_INTERVAL: Duration = Duration::from_mins(1);
const ACTIVE_EVICTION_STEP_INTERVAL: Duration = Duration::from_secs(2);
const ORPHAN_GC_MAX_PER_RUN: usize = 500;
/// 手动维护的 WAL 截断遇到活跃读者时，最多尝试的轮数。
const CHECKPOINT_TRUNCATE_ATTEMPTS: u32 = 3;
const CHECKPOINT_RETRY_DELAY: Duration = Duration::from_millis(50);
static BLOB_SCAN: std::sync::OnceLock<std::sync::Mutex<BlobMaintenance>> =
    std::sync::OnceLock::new();

#[derive(Default)]
struct BlobMaintenance {
    scanner: crate::maintenance_scan::BlobScan,
    eviction: crate::maintenance_cache::BodyCacheEviction,
}

fn maintenance_schedule(now: Instant) -> (Option<Duration>, bool) {
    BLOB_SCAN
        .get_or_init(std::sync::Mutex::default)
        .lock()
        .map(|state| {
            (
                state.scanner.cooldown_remaining(now),
                state.eviction.has_more(),
            )
        })
        .unwrap_or_default()
}
/// 缓存变更或主动触发维护时唤醒后台维护循环，替代无条件每分钟打开数据库。
pub(crate) static MAINTENANCE_WAKE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

/// 供外部触发一轮缓存/维护扫描的事件唤醒。
pub fn wake_maintenance() {
    MAINTENANCE_WAKE.notify_one();
}

/// 计算维护循环下一次睡眠时长：冷却期内直接睡到冷却或全量维护到期，避免空转开库。
fn next_maintenance_sleep(
    now: Instant,
    next_full: Instant,
    next_directory: Instant,
    scan_cooldown: Option<Duration>,
    next_eviction: Option<Instant>,
) -> Duration {
    let until_scan = scan_cooldown.unwrap_or_else(|| next_directory.saturating_duration_since(now));
    let until_eviction =
        next_eviction.map_or(Duration::MAX, |at| at.saturating_duration_since(now));
    next_full
        .saturating_duration_since(now)
        .min(until_scan)
        .min(until_eviction)
        .max(Duration::from_secs(1))
}

/// 启动后台维护循环（延迟首轮，避免抢占冷启动）。
pub fn spawn_maintenance_worker() {
    crate::platform::spawn(async {
        let mut cause = tokio::select! {
            () = MAINTENANCE_WAKE.notified() => Wake::Signal,
            () = tokio::time::sleep(STARTUP_DELAY) => Wake::Startup,
        };
        let mut next_full = std::time::Instant::now();
        let mut next_directory = next_full;
        let mut next_eviction = next_full;
        let mut next_database = None;
        loop {
            worker_telemetry::wake(Worker::Maintenance, cause);
            let now = std::time::Instant::now();
            let full = now >= next_full;
            if full {
                next_full = now + MAINTENANCE_INTERVAL;
            }
            let (cooldown, eviction_pending) = maintenance_schedule(now);
            let directory = full
                || (cooldown.is_none() && (now >= next_directory || matches!(cause, Wake::Signal)));
            let evict = eviction_pending && now >= next_eviction;
            if full
                || directory
                || next_database.is_some_and(|at| now >= at)
                || matches!(cause, Wake::Signal)
            {
                let pending = crate::platform::spawn_blocking(database::run_round)
                    .await
                    .unwrap_or(true);
                next_database = pending.then(|| Instant::now() + ACTIVE_SCAN_STEP_INTERVAL);
            }
            let outcome = if directory || evict {
                if matches!(
                    crate::platform::spawn_blocking(move || {
                        if full {
                            run_maintenance_round_sync()
                        } else {
                            run_cache_round_sync(directory)
                        }
                    })
                    .await,
                    Ok(Ok(_))
                ) {
                    Round::Completed
                } else {
                    eprintln!("[maintenance] MAINTENANCE_ROUND_FAILED");
                    Round::Failed
                }
            } else {
                Round::Skipped
            };
            worker_telemetry::finish(Worker::Maintenance, outcome);
            let post_now = std::time::Instant::now();
            if directory {
                next_directory = post_now + ACTIVE_SCAN_STEP_INTERVAL;
            }
            if directory || evict {
                next_eviction = post_now + ACTIVE_EVICTION_STEP_INTERVAL;
            }
            let (cooldown, eviction_pending) = maintenance_schedule(post_now);
            let fast_due = eviction_pending.then(|| {
                if crate::app_lock_blocks_background_work() {
                    post_now + ACTIVE_SCAN_STEP_INTERVAL
                } else {
                    next_eviction
                }
            });
            let sleep_for =
                next_maintenance_sleep(post_now, next_full, next_directory, cooldown, fast_due)
                    .min(
                        next_database
                            .map_or(Duration::MAX, |at| at.saturating_duration_since(post_now)),
                    );
            cause = tokio::select! {
                () = MAINTENANCE_WAKE.notified() => Wake::Signal,
                () = tokio::time::sleep(sleep_for) => Wake::Timer,
            };
        }
    });
}

fn run_cache_round_sync(scan_files: bool) -> Result<MaintenanceReportDto, String> {
    if crate::app_lock_blocks_background_work() {
        return Ok(MaintenanceReportDto::default());
    }
    let paths = AppPaths::default_paths().map_err(|e| e.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|e| e.to_string())?;
    if config.storage.body_cache_max_bytes == 0 && !config.storage.orphan_gc_enabled {
        if let Ok(mut state) = BLOB_SCAN.get_or_init(std::sync::Mutex::default).try_lock() {
            state.eviction = crate::maintenance_cache::BodyCacheEviction::default();
        }
        return Ok(MaintenanceReportDto::default());
    }
    let store = MailboxStore::open_app_database(&paths).map_err(|e| e.to_string())?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|e| e.to_string())?;
    maintain_blobs(&store, &blobs, &paths, &config, scan_files)
}

fn run_maintenance_round_sync() -> Result<MaintenanceReportDto, String> {
    if crate::app_lock_blocks_background_work() {
        return Ok(MaintenanceReportDto::default());
    }
    run_maintenance_round(CheckpointMode::Passive)
}

/// 手动触发一轮维护。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn storage_maintenance_run() -> Result<MaintenanceReportDto, String> {
    crate::require_app_unlocked()?;
    crate::platform::spawn_blocking(|| {
        if database::run_round() {
            wake_maintenance();
        }
        run_maintenance_round(CheckpointMode::Truncate)
    })
    .await
    .map_err(|error| error.to_string())?
}

const STORAGE_USAGE_TTL: Duration = Duration::from_mins(1);
static STORAGE_USAGE_CACHE: tokio::sync::Mutex<Option<(Instant, StorageUsageDto)>> =
    tokio::sync::Mutex::const_new(None);

/// 本地存储用量快照。磁盘及 SQL 扫描走普通列表之外的阻塞线程。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn storage_usage(request_id: Option<Uuid>) -> Result<StorageUsageDto, String> {
    let request = ReadRequest::begin(request_id)?;
    crate::require_app_unlocked()?;
    let mut cache = request
        .cancellation
        .wait(STORAGE_USAGE_CACHE.lock())
        .await?;
    crate::require_app_unlocked()?;
    request.cancellation.check()?;
    if let Some((updated, snapshot)) = cache.as_ref()
        && updated.elapsed() < STORAGE_USAGE_TTL
    {
        return Ok(snapshot.clone());
    }
    let cancellation = request.cancellation.clone();
    let snapshot = crate::platform::spawn_blocking(move || scan_storage_usage(&cancellation))
        .await
        .map_err(|error| error.to_string())??;
    crate::require_app_unlocked()?;
    request.cancellation.check()?;
    *cache = Some((Instant::now(), snapshot.clone()));
    Ok(snapshot)
}

fn scan_storage_usage(cancellation: &ReadCancellation) -> Result<StorageUsageDto, String> {
    cancellation.check()?;
    crate::require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let db_path = paths.database_file();
    let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
    let (blobs_bytes, blobs_file_count) = dir_size_and_count(&paths.blob_dir(), cancellation)?;
    cancellation.check()?;
    let database_bytes = file_len(&db_path)?;
    let wal_bytes = file_len(&wal_path)?;
    let store =
        MailboxStore::open_app_database_read_only(&paths).map_err(|error| error.to_string())?;
    cancellation.with_sql(&store, |store| {
        Ok(StorageUsageDto {
            database_bytes,
            wal_bytes,
            blobs_bytes,
            blobs_file_count,
            message_count: store.message_count().map_err(|error| error.to_string())?,
            messages_with_body: store
                .messages_with_body_count()
                .map_err(|error| error.to_string())?,
            body_cache_bytes: store
                .body_cache_bytes()
                .map_err(|error| error.to_string())?,
            account_count: store.account_count().map_err(|error| error.to_string())?,
            schema_current: store
                .is_schema_current()
                .map_err(|error| error.to_string())?,
            updated_at_epoch: crate::runtime::now(),
        })
    })
}

/// 存储占用数据。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct StorageUsageDto {
    /// 已发现的完整正文缓存字节数；共享引用只计一次。
    pub body_cache_bytes: u64,
    /// 数据库字节。
    pub database_bytes: u64,
    /// WAL字节。
    pub wal_bytes: u64,
    /// Blob字节。
    pub blobs_bytes: u64,
    /// Blob文件数量。
    pub blobs_file_count: u64,
    /// 邮件数量。
    pub message_count: u32,
    /// 邮件附有正文。
    pub messages_with_body: u32,
    /// 账户数量。
    pub account_count: u32,
    /// 是否结构版本当前。
    pub schema_current: bool,
    /// 更新时间（Unix 秒）。
    pub updated_at_epoch: i64,
}

/// 维护结果报告数据。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub struct MaintenanceReportDto {
    /// 垃圾邮件已删除。
    pub junk_deleted: usize,
    /// 已删除文件夹已删除。
    pub trash_deleted: usize,
    /// Blob已删除。
    pub blobs_deleted: usize,
    /// 孤立项已删除。
    pub orphan_deleted: usize,
    /// 是否WAL检查点是否成功。
    pub wal_checkpoint_ok: bool,
}

#[derive(Clone, Copy)]
enum CheckpointMode {
    Passive,
    Truncate,
}

fn run_maintenance_round(checkpoint_mode: CheckpointMode) -> Result<MaintenanceReportDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|e| e.to_string())?;
    let store = MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?;
    let blobs = BlobStore::open_app_blobs(&paths).ok();
    let mut report = MaintenanceReportDto::default();

    let accounts = store.list_accounts().map_err(|error| error.to_string())?;
    let junk_days = config.storage.junk_retention_days.max(1);
    let trash_days = config.storage.trash_retention_days;

    for account in &accounts {
        if crate::app_lock_blocks_background_work() {
            return Ok(report);
        }
        if protocol_enqueues_message_server_ops(account.protocol)
            && !should_enqueue_message_server_ops(account, &config)
        {
            continue;
        }
        report.junk_deleted += crate::folder::purge_aged_special_use_messages(
            &store, &paths, account, &config, "junk", junk_days,
        )
        .unwrap_or(0);

        if trash_days > 0 {
            report.trash_deleted += crate::folder::purge_aged_special_use_messages(
                &store, &paths, account, &config, "trash", trash_days,
            )
            .unwrap_or(0);
        }
    }

    if crate::app_lock_blocks_background_work() {
        return Ok(report);
    }
    if let Some(blobs) = blobs.as_ref() {
        let result = maintain_blobs(&store, blobs, &paths, &config, true)?;
        report.blobs_deleted = result.blobs_deleted;
        report.orphan_deleted = result.orphan_deleted;
    }

    report.wal_checkpoint_ok = checkpoint_once(
        &store,
        &paths.database_file().with_extension("sqlite-wal"),
        checkpoint_mode,
    );
    if report.junk_deleted > 0
        || report.trash_deleted > 0
        || report.blobs_deleted > 0
        || report.orphan_deleted > 0
    {
        eprintln!(
            "[maintenance] junk={} trash={} blob_files≈{} orphan={} wal_ok={}",
            report.junk_deleted,
            report.trash_deleted,
            report.blobs_deleted,
            report.orphan_deleted,
            report.wal_checkpoint_ok
        );
    }
    Ok(report)
}

fn maintain_blobs(
    store: &MailboxStore,
    blobs: &BlobStore,
    paths: &AppPaths,
    config: &AppConfig,
    scan_files: bool,
) -> Result<MaintenanceReportDto, String> {
    let mut report = MaintenanceReportDto::default();
    if crate::app_lock_blocks_background_work() {
        return Ok(report);
    }
    // 覆盖整个扫描/逐出生命周期；手动轮次与后台轮次不并发消费 cursor。
    let mut state = match BLOB_SCAN.get_or_init(std::sync::Mutex::default).try_lock() {
        Ok(scan) => scan,
        Err(std::sync::TryLockError::WouldBlock) => return Ok(report),
        Err(e) => return Err(e.to_string()),
    };
    let files = if scan_files {
        state
            .scanner
            .next(&paths.blob_dir(), 1000, Duration::from_millis(200))?
    } else if state.eviction.has_more() {
        Vec::new()
    } else {
        return Ok(report);
    };
    let maintenance = crate::maintenance_cache::maintain_body_cache(
        store,
        blobs,
        &files,
        config.storage.body_cache_max_bytes,
        &mut state.eviction,
    );
    let (deleted, processed) = match maintenance {
        Ok(result) => result,
        Err(error) => {
            state.scanner.defer(&files);
            return Err(error);
        }
    };
    report.blobs_deleted = deleted;
    // 未处理部分放回 cursor，下一轮优先续扫；不会因为时间预算丢弃尾部文件。
    if processed < files.len() {
        state.scanner.defer(&files[processed..]);
    }
    if scan_files && config.storage.orphan_gc_enabled {
        let processed_files = &files[..processed];
        if crate::app_lock_blocks_background_work() {
            state.scanner.defer(processed_files);
            return Ok(report);
        }
        let (deleted, deferred) =
            match orphan_gc(store, blobs, ORPHAN_GC_MAX_PER_RUN, processed_files) {
                Ok(result) => result,
                Err(error) => {
                    state.scanner.defer(processed_files);
                    return Err(error);
                }
            };
        report.orphan_deleted = deleted;
        state.scanner.defer(&deferred);
    }
    Ok(report)
}

/// 后台只回写当前可处理的帧。手动维护在截断遇到活跃读者时按固定上限重试，
/// 仍然 busy 就如实上报失败，不阻塞后续写入推进。
fn checkpoint_once(store: &MailboxStore, wal_path: &Path, mode: CheckpointMode) -> bool {
    let attempts = match mode {
        CheckpointMode::Truncate => CHECKPOINT_TRUNCATE_ATTEMPTS,
        CheckpointMode::Passive => 1,
    };
    for attempt in 1..=attempts {
        let started = Instant::now();
        let before = fs::metadata(wal_path)
            .map(|metadata| metadata.len())
            .unwrap_or_default();
        let (mode_label, checkpoint) = match mode {
            CheckpointMode::Passive => ("passive", store.wal_checkpoint_passive()),
            CheckpointMode::Truncate => ("truncate", store.wal_checkpoint_truncate()),
        };
        match checkpoint {
            Ok(result) => {
                let completed = result.completed();
                let after = fs::metadata(wal_path)
                    .map(|metadata| metadata.len())
                    .unwrap_or_default();
                eprintln!(
                    "[maintenance] wal checkpoint mode={mode_label} attempt={attempt}/{attempts} completed={completed} busy={} elapsed_ms={} bytes_before={before} bytes_after={after} frames={} checkpointed={}",
                    result.busy,
                    started.elapsed().as_millis(),
                    result.log_frames,
                    result.checkpointed_frames
                );
                if completed {
                    return true;
                }
                match checkpoint_retry_delay(attempt, result.busy, attempts) {
                    Some(delay) => std::thread::sleep(delay),
                    None => return false,
                }
            }
            Err(error) => {
                eprintln!(
                    "[maintenance] wal checkpoint mode={mode_label} attempt={attempt}/{attempts} failed: {error}"
                );
                return false;
            }
        }
    }
    false
}

/// 重试决策：只在 busy 且未达上限时再试一次，其余情况直接收手。
fn checkpoint_retry_delay(attempt: u32, busy: bool, max_attempts: u32) -> Option<Duration> {
    (busy && attempt < max_attempts).then_some(CHECKPOINT_RETRY_DELAY)
}

fn orphan_gc(
    store: &MailboxStore,
    blobs: &BlobStore,
    max_delete: usize,
    orphans: &[String],
) -> Result<(usize, Vec<String>), String> {
    let candidates = orphans
        .iter()
        .filter(|rel| !rel.contains("..") && !Path::new(rel).is_absolute())
        .cloned()
        .collect::<Vec<_>>();
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_hours(24))
        .ok_or_else(|| "无法计算孤儿回收最小年龄".to_owned())?;
    let to_delete = store
        .filter_orphaned_blob_refs(&candidates)
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut processed = 0;
    let mut deleted = 0;
    for reference in to_delete.iter().take(max_delete) {
        if start.elapsed() >= Duration::from_millis(250) {
            break;
        }
        if blobs
            .delete_ref_if_old(reference, cutoff)
            .map_err(|error| error.to_string())?
        {
            deleted += 1;
        }
        processed += 1;
    }
    Ok((deleted, to_delete[processed..].to_vec()))
}

fn file_len(path: &Path) -> Result<u64, String> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(format!("无法读取存储文件用量：{error}")),
    }
}

fn dir_size_and_count(root: &Path, cancellation: &ReadCancellation) -> Result<(u64, u64), String> {
    let mut bytes = 0u64;
    let mut count = 0u64;
    let mut stack = vec![root.to_path_buf()];
    let mut inspected = 0usize;
    while let Some(dir) = stack.pop() {
        cancellation.check()?;
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("无法扫描正文缓存：{error}")),
        };
        for entry in entries {
            cancellation.check()?;
            if inspected.is_multiple_of(256) {
                crate::require_app_unlocked()?;
            }
            inspected = inspected.saturating_add(1);
            let entry = entry.map_err(|error| format!("无法扫描正文缓存：{error}"))?;
            let file_type = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("无法读取正文缓存目录项：{error}")),
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                match entry.metadata() {
                    Ok(meta) => {
                        bytes = bytes.saturating_add(meta.len());
                        count = count.saturating_add(1);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(format!("无法读取正文缓存文件：{error}")),
                }
            }
        }
    }
    Ok((bytes, count))
}
