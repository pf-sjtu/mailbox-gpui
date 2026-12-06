use super::*;

/// 启动时自愈历史 subject：
/// 1) 仍含 `=?...?=` 的 RFC 2047 encoded-word；
/// 2) UTF-8 被按 Latin-1/byte-as-char 误解码的 mojibake（临时邮箱 pin 等路径历史残留）。
///    后台补齐缺失的 FTS 索引（历史同步漏写）。分批执行，避免阻塞启动。
///
/// 返回累计补齐条数。
pub(crate) fn reindex_missing_search_index() -> Result<usize, String> {
    if app_lock_blocks_background_work() {
        return Ok(0);
    }
    let service = crate::database::service().map_err(|e| e.to_string())?;
    let mut total = 0usize;
    // 每批 200；最多 50 批（1 万封）避免启动无限占用
    for _ in 0..50 {
        if app_lock_blocks_background_work() {
            break;
        }
        let batch = service
            .write_blocking(|store| store.reindex_missing_search_from_envelopes(200))
            .map_err(|e| e.to_string())?;
        total += batch;
        if batch == 0 {
            break;
        }
    }
    if total > 0 {
        eprintln!("[heal] reindexed {total} messages missing from search_index");
    }
    if !app_lock_blocks_background_work() {
        let recipient_repair = crate::ews_sync::repair_locally_cached_recipients(service);
        super::search_positions::rebuild(service)?;
        recipient_repair.map_err(|error| error.to_string())?;
    }
    Ok(total)
}

pub(crate) fn with_db_read<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&MailboxStore) -> mailbox_core::AppResult<T> + Send + 'static,
{
    require_app_unlocked()?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .read_blocking(operation)
        .map_err(|error| error.to_string())
}

pub(crate) async fn with_db_read_async<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&MailboxStore) -> mailbox_core::AppResult<T> + Send + 'static,
{
    require_app_unlocked()?;
    let result = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(operation)
        .await
        .map_err(|error| error.to_string())?;
    require_app_unlocked()?;
    Ok(result)
}

pub(crate) fn with_db_write<T, F>(operation: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&MailboxStore) -> mailbox_core::AppResult<T> + Send + 'static,
{
    require_app_unlocked()?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write_blocking(operation)
        .map_err(|error| error.to_string())
}

pub(crate) fn open_mailbox_store_for_command(paths: &AppPaths) -> Result<MailboxStore, String> {
    require_app_unlocked()?;
    MailboxStore::open_app_database(paths).map_err(|error| error.to_string())
}

pub(crate) fn heal_encoded_subjects() -> Result<usize, String> {
    use mailbox_backends::imap::{decode_rfc2047, fix_utf8_mojibake};
    if app_lock_blocks_background_work() {
        return Ok(0);
    }
    let service = crate::database::service().map_err(|e| e.to_string())?;
    let mut healed = 0;
    for _ in 0..25 {
        if app_lock_blocks_background_work() {
            break;
        }
        let Some(batch) = service
            .read_blocking(|store| store.next_subject_repair_batch(200))
            .map_err(|error| error.to_string())?
        else {
            break;
        };
        let cursor = batch.last().map(|(id, _)| id.clone());
        let updates = batch
            .into_iter()
            .filter_map(|(id, raw)| {
                let decoded = fix_utf8_mojibake(&decode_rfc2047(&raw));
                (decoded != raw).then_some((id, raw, decoded))
            })
            .collect();
        if app_lock_blocks_background_work() {
            break;
        }
        let completed = cursor.is_none();
        healed += service
            .write_blocking(move |store| {
                store.commit_subject_repair_batch(updates, cursor.as_deref())
            })
            .map_err(|error| error.to_string())?;
        if completed {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    if healed > 0 {
        eprintln!("[heal] fixed {healed} message subjects (RFC2047 / mojibake)");
    }
    Ok(healed)
}

/// 启动自愈：`date_epoch IS NULL` 且有正文 blob 的历史邮件，从 MIME `Date` 头回填。
///
/// 启动时有时间与条目预算，按主键续扫。裸 HTML 或部分正文不用于回填。
/// 只读 blob + 写 `date_epoch`，不触碰其他用户数据，不做网络 I/O。
pub(crate) fn heal_missing_dates() -> Result<usize, String> {
    static DATE_REPAIR: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = DATE_REPAIR.lock().map_err(|error| error.to_string())?;
    if app_lock_blocks_background_work() {
        return Ok(0);
    }
    let paths = mailbox_core::AppPaths::default_paths().map_err(|e| e.to_string())?;
    let service = crate::database::service().map_err(|e| e.to_string())?;
    let blobs = mailbox_storage::BlobStore::open_app_blobs(&paths).map_err(|e| e.to_string())?;
    run_date_repair(service, &blobs, Duration::from_secs(1))
}

fn run_date_repair(
    service: &mailbox_storage::DbService,
    blobs: &BlobStore,
    pause: Duration,
) -> Result<usize, String> {
    let mut total = 0;
    while !app_lock_blocks_background_work() {
        let (healed, pending) = heal_missing_dates_slice(service, blobs)?;
        total += healed;
        if total != 0 || pending {
            eprintln!("[heal] MIME date repair: total={total}, pending={pending}");
        }
        if !pending {
            break;
        }
        std::thread::sleep(pause);
    }
    Ok(total)
}

/// 在给定 `paths` 上执行 `date_epoch` 回填（与默认路径入口分离以便测试）。
#[cfg(test)]
pub(crate) fn heal_missing_dates_at(paths: &mailbox_core::AppPaths) -> Result<usize, String> {
    let service = mailbox_storage::DbService::open_app(paths).map_err(|e| e.to_string())?;
    let blobs = mailbox_storage::BlobStore::open_app_blobs(paths).map_err(|e| e.to_string())?;
    run_date_repair(&service, &blobs, Duration::ZERO)
}

fn heal_missing_dates_slice(
    service: &mailbox_storage::DbService,
    blobs: &BlobStore,
) -> Result<(usize, bool), String> {
    let started = std::time::Instant::now();
    let legacy_deadline = started + Duration::from_secs(2);
    let deadline = started + Duration::from_secs(4);
    let mut legacy_pending = true;
    let mut reverted = 0;
    // 优先完成历史兜底恢复，再按校正后的游标回填 MIME 日期。
    // 每次提交独立短事务，让其它写任务在批次之间推进。
    while !app_lock_blocks_background_work() && std::time::Instant::now() < legacy_deadline {
        match service.write_blocking(move |store| {
            if std::time::Instant::now() >= legacy_deadline || app_lock_blocks_background_work() {
                return Ok(Some(0));
            }
            store.revert_created_at_backfilled_dates_batch(200)
        }) {
            Ok(Some(count)) => reverted += count,
            Ok(None) => {
                legacy_pending = false;
                break;
            }
            Err(error) => {
                return Err(error.to_string());
            }
        }
    }
    if reverted > 0 {
        eprintln!("[heal] reverted {reverted} created_at-backfilled date_epoch");
    }
    if legacy_pending {
        return Ok((0, true));
    }
    let mut healed = 0usize;
    let mut completed = false;
    for _ in 0..12 {
        if app_lock_blocks_background_work() || std::time::Instant::now() >= deadline {
            break;
        }
        let batch = service
            .read_blocking(|store| store.next_date_repair_batch(100))
            .map_err(|error| error.to_string())?;
        if batch.is_empty() {
            completed = service
                .write_blocking(move |store| {
                    if app_lock_blocks_background_work() {
                        return Ok(false);
                    }
                    store.commit_date_repair_batch(Vec::new(), "")?;
                    Ok(true)
                })
                .map_err(|error| error.to_string())?;
            break;
        }
        let mut updates = Vec::new();
        let mut cursor = None;
        for (message_id, body_ref) in batch {
            if app_lock_blocks_background_work() || std::time::Instant::now() >= deadline {
                break;
            }
            cursor = Some(message_id.clone());
            let Some(epoch) = recover_mime_date(blobs, &body_ref) else {
                continue;
            };
            updates.push((message_id, body_ref, epoch));
        }
        if app_lock_blocks_background_work() {
            break;
        }
        if let Some(cursor) = cursor {
            // 只在本轮仍在运行且尚未锁定时发布已经完成的批次。
            healed += service
                .write_blocking(move |store| {
                    if app_lock_blocks_background_work() {
                        return Ok(0);
                    }
                    store.commit_date_repair_batch(updates, &cursor)
                })
                .map_err(|error| error.to_string())?;
        }
    }
    Ok((healed, !completed))
}

fn recover_mime_date(blobs: &BlobStore, body_ref: &str) -> Option<i64> {
    use std::io::Read;
    const HEADER_BYTES: usize = 64 * 1024;
    const MAX_AUTHENTICATED_BLOB_BYTES: usize = 8 * 1024 * 1024;
    let bytes = if let Some(reader) = blobs.open_read_stream(body_ref).ok()? {
        let mut prefix = Vec::new();
        reader
            .take(HEADER_BYTES as u64)
            .read_to_end(&mut prefix)
            .ok()?;
        prefix
    } else {
        let mut bytes = blobs
            .read_complete_bounded(body_ref, MAX_AUTHENTICATED_BLOB_BYTES)
            .ok()?;
        bytes.truncate(HEADER_BYTES);
        bytes
    };
    if String::from_utf8_lossy(&bytes)
        .trim_start()
        .starts_with('<')
    {
        return None;
    }
    mail_parser::MessageParser::default()
        .parse_headers(&bytes)?
        .date()
        .map(mail_parser::DateTime::to_timestamp)
}

/// 读取数据库加密状态。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub async fn database_encryption_status() -> Result<DatabaseEncryptionStatusDto, String> {
    crate::platform::spawn_blocking(|| {
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
        database_encryption_status_from_config(&config, &AppSecretStore, &paths)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// 设置数据库加密。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn database_encryption_set(
    request: DatabaseEncryptionSetRequestDto,
) -> Result<DatabaseEncryptionStatusDto, String> {
    crate::platform::spawn_blocking(move || set_database_encryption(request))
        .await
        .map_err(|error| error.to_string())?
}

fn set_database_encryption(
    request: DatabaseEncryptionSetRequestDto,
) -> Result<DatabaseEncryptionStatusDto, String> {
    static CHANGE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    require_app_unlocked()?;
    let _change = CHANGE_LOCK
        .lock()
        .map_err(|_| "数据库加密配置锁不可用".to_owned())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let mut config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    update_database_encryption_config_with_paths(&mut config, &secrets, request, &paths)?;
    let status = database_encryption_status_from_config(&config, &secrets, &paths)?;
    if config.database_encryption.enabled {
        crate::ai::remove_legacy_inbox_summary_cache(&paths)?;
    }
    AppConfig::update_at_paths(&paths, |stored| {
        stored.database_encryption = config.database_encryption.clone();
    })
    .map_err(|error| error.to_string())?;
    Ok(status)
}
