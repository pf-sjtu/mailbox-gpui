use super::*;
use crate::runtime::{
    OwnedSemaphorePermit, acquire_account, acquire_network_background, authentication_rejected,
};
use crate::sync_commands::{
    build_imap_client, load_or_infer_server_config, login_username, resolve_imap_credentials_fresh,
};
use mailbox_backends::ImapTextBodyFetch;
use mailbox_core::ImapMessageUid;
use mailbox_sync::imap::{ImapBackendAuth, ImapMailboxBackend};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// 单账户一次 IMAP 会话内批量拉取的最大 UID 数。
const BODY_BATCH_SIZE: usize = 20;
/// 一轮正文阶段最多处理的候选数。
const BODY_CANDIDATE_LIMIT: u32 = 200;
/// 一轮最多远端回填的缺日期邮件数（信封匹配按文件夹一次扫描，代价低）。
const MISSING_DATE_LIMIT: u32 = 500;

/// 正文阶段：返回 `(成功下载数, 失败数)`。
pub(crate) async fn run_body_stage(
    triage: &mailbox_core::AiTriageConfig,
    paths: &AppPaths,
) -> (usize, usize) {
    if !triage.auto_download_enabled {
        return (0, 0);
    }
    let Ok(db) = crate::database::service() else {
        return (0, 0);
    };
    // 不再把 created_at 写入 date_epoch 兜底：读侧本就 COALESCE 显示，
    // 写库会掩盖「日期缺失」使远端信封回填永久失格。
    // 历史污染由启动时 heal_missing_dates_at 先 revert 修复。
    let now = now_epoch_secs();
    let cutoff = now.saturating_sub(i64::from(triage.scope_days) * 86_400);
    let retry_before = now.saturating_sub(TRIAGE_RETRY_COOLDOWN_SECS);
    let transient_before = now.saturating_sub(TRIAGE_TRANSIENT_COOLDOWN_SECS);
    let Ok(candidates) = db
        .read(move |store| {
            store.list_ai_body_candidates(
                cutoff,
                retry_before,
                transient_before,
                TRIAGE_MAX_ATTEMPTS,
                BODY_CANDIDATE_LIMIT,
            )
        })
        .await
    else {
        return (0, 0);
    };
    // 缺日期远端回填候选：历史裸 HTML blob 无 MIME 头，且多数没有 UID 映射，
    // 需先按文件夹信封匹配找回日期/映射（见 heal_folder_missing_dates），
    // 找回映射的邮件再并入本轮正文拉取。
    let missing_dates = db
        .read(move |store| {
            store.list_ai_missing_date_candidates(
                retry_before,
                transient_before,
                TRIAGE_MAX_ATTEMPTS,
                MISSING_DATE_LIMIT,
            )
        })
        .await
        .unwrap_or_default();
    let groups = group_body_candidates(candidates, missing_dates);
    if groups.is_empty() {
        return (0, 0);
    }
    // 跨账户并行受 body_concurrency 限制；同账户天然串行（每账户一个 task + 账户锁）。
    let semaphore = Arc::new(Semaphore::new(triage.body_concurrency.max(1) as usize));
    let mut tasks = Vec::with_capacity(groups.len());
    for (account_id, work) in groups {
        let semaphore = Arc::clone(&semaphore);
        let paths = paths.clone();
        tasks.push(crate::platform::spawn(async move {
            let count = work.total();
            let Ok(_permit) = semaphore.acquire_owned().await else {
                return (0, count);
            };
            run_account_body_stage(account_id, work, &paths).await
        }));
    }
    let mut done = 0;
    let mut failed = 0;
    for task in tasks {
        if let Ok((ok, err)) = task.await {
            done += ok;
            failed += err;
        }
    }
    (done, failed)
}

/// 单账户工作项：正文候选 + 缺日期候选（按文件夹分组，先做信封匹配回填）。
struct AccountWork {
    body_ids: Vec<mailbox_core::MessageId>,
    /// `(folder_id, 该文件夹内缺日期 message_id 列表)`。
    date_groups: Vec<(mailbox_core::FolderId, Vec<mailbox_core::MessageId>)>,
}

impl AccountWork {
    fn total(&self) -> usize {
        self.body_ids.len()
            + self
                .date_groups
                .iter()
                .map(|(_, ids)| ids.len())
                .sum::<usize>()
    }
}

/// 候选按账户分组（保持候选原有 date 降序；输出顺序按账户首次出现）。
/// 缺日期候选按 `(账户, 文件夹)` 二级分组，供信封匹配回填。
fn group_body_candidates(
    candidates: Vec<(
        mailbox_core::MessageId,
        mailbox_core::AccountId,
        mailbox_core::FolderId,
    )>,
    missing_dates: Vec<(
        mailbox_core::MessageId,
        mailbox_core::AccountId,
        mailbox_core::FolderId,
    )>,
) -> Vec<(mailbox_core::AccountId, AccountWork)> {
    let mut order: Vec<mailbox_core::AccountId> = Vec::new();
    let mut works: HashMap<mailbox_core::AccountId, AccountWork> = HashMap::new();
    for (message_id, account_id, _folder_id) in candidates {
        works
            .entry(account_id)
            .or_insert_with(|| {
                order.push(account_id);
                AccountWork {
                    body_ids: Vec::new(),
                    date_groups: Vec::new(),
                }
            })
            .body_ids
            .push(message_id);
    }
    let mut date_group_index: HashMap<(mailbox_core::AccountId, mailbox_core::FolderId), usize> =
        HashMap::new();
    for (message_id, account_id, folder_id) in missing_dates {
        let work = works.entry(account_id).or_insert_with(|| {
            order.push(account_id);
            AccountWork {
                body_ids: Vec::new(),
                date_groups: Vec::new(),
            }
        });
        if work.body_ids.contains(&message_id) {
            continue;
        }
        let index = *date_group_index
            .entry((account_id, folder_id))
            .or_insert_with(|| {
                work.date_groups.push((folder_id, Vec::new()));
                work.date_groups.len() - 1
            });
        work.date_groups[index].1.push(message_id);
    }
    order
        .into_iter()
        .map(|account_id| {
            (
                account_id,
                works.remove(&account_id).unwrap_or(AccountWork {
                    body_ids: Vec::new(),
                    date_groups: Vec::new(),
                }),
            )
        })
        .collect()
}

/// 单账户正文阶段：账户锁 + 网络闸 → 构建客户端 → 缺日期信封匹配回填 →
/// ≤20/批拉取正文 → 落库。认证失败整账户本轮跳过（不逐条重试撞登录墙）。
/// 后台许可：账户 lane + 网络闸。
///
/// 收信任务也要这两把锁，所以**必须按批申请/释放**：整账户 200 条常驻会把
/// 同账户的收信和其余账户的网络额度一起卡住。
async fn acquire_background(
    account_id: Uuid,
) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
    let lane = acquire_account(account_id).await.ok()?;
    let network = acquire_network_background().await.ok()?;
    Some((lane, network))
}

/// 单账户正文阶段：缺日期信封匹配回填 → ≤20/批拉取正文 → 落库。
/// 认证失败整账户本轮跳过（不逐条重试撞登录墙）。
async fn run_account_body_stage(
    account_id: Uuid,
    work: AccountWork,
    paths: &AppPaths,
) -> (usize, usize) {
    let total = work.total();
    let Ok(db) = crate::database::service() else {
        return (0, total);
    };
    let prepared = db
        .write(move |store| {
            let account = store
                .account_by_id(account_id)?
                .ok_or_else(|| AppError::NotFound {
                    code: "ACCOUNT_NOT_FOUND".to_owned(),
                    message: format!("account not found: {account_id}"),
                })?;
            let server_config = load_or_infer_server_config(store, &account)
                .map_err(|message| AppError::validation("TRIAGE_SERVER_CONFIG", message))?;
            let client = build_imap_client(account_id, &server_config, store)
                .map_err(|message| AppError::validation("TRIAGE_IMAP_CLIENT", message))?;
            Ok((account, server_config, client))
        })
        .await;
    let Ok((account, server_config, client)) = prepared else {
        eprintln!("[triage] account {account_id} skipped: client/credential prepare failed");
        return (0, total);
    };
    let credentials = match resolve_imap_credentials_fresh(account_id, &account) {
        Ok(credentials) => credentials,
        Err(error) => {
            eprintln!("[triage] account {account_id} credentials failed: {error}");
            return (0, total);
        }
    };
    let Ok(store) = MailboxStore::open_app_database(paths) else {
        return (0, total);
    };
    let backend = ImapMailboxBackend::new(
        account_id,
        Arc::new(Mutex::new(store)),
        Arc::new(client),
        ImapBackendAuth {
            username: login_username(&account, &server_config),
            secret: credentials.secret,
            secret_kind: credentials.secret_kind,
        },
    );
    let Ok(blobs) = BlobStore::open_app_blobs(paths) else {
        return (0, total);
    };
    // 缺日期远端回填：按文件夹信封匹配找回 date_epoch 与 UID 映射；
    // 找回映射的邮件并入本轮正文拉取（顺带把裸 HTML blob 升级为真 MIME）。
    let Some(permits) = acquire_background(account_id).await else {
        return (0, total);
    };
    let (healed_ids, mut failed) =
        heal_missing_dates(&backend, db, account_id, &work.date_groups).await;
    drop(permits);
    let mut message_ids = work.body_ids;
    message_ids.extend(healed_ids);
    let mut done = 0;
    for chunk in message_ids.chunks(BODY_BATCH_SIZE) {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        // 每批重新申请：批间让出账户 lane，收信任务可以插队。
        let Some(permits) = acquire_background(account_id).await else {
            break;
        };
        let outcome = backend.fetch_text_bodies_with_mapping(chunk).await;
        drop(permits);
        match outcome {
            Ok(results) => {
                for (message_id, mapping, result) in results {
                    match persist_text_body(db, &blobs, message_id, mapping, &result).await {
                        Ok(BodyPrefetchOutcome::Published) => done += 1,
                        Ok(BodyPrefetchOutcome::Superseded) => {}
                        Ok(BodyPrefetchOutcome::FetchFailed) => failed += 1,
                        Err(error) => {
                            failed += 1;
                            eprintln!("[triage] persist body {message_id} failed: {error}");
                        }
                    }
                }
            }
            Err(error) => {
                failed += chunk.len();
                let text = error.to_string();
                eprintln!("[triage] body fetch account {account_id} failed: {text}");
                if authentication_rejected(&text) {
                    // 认证失败：整账户本轮直接跳过，不逐批重试。
                    break;
                }
            }
        }
    }
    (done, failed)
}

/// 缺日期远端回填编排：先按邮件所在文件夹做信封匹配；未命中的再到同账户
/// 其余文件夹兜底（可能被服务端规则/用户挪走，命中则纠正本地 `folder_id`）。
/// 返回 `(找回 UID 映射可继续拉正文的 id, 未匹配计入失败的条数)`。
async fn heal_missing_dates(
    backend: &ImapMailboxBackend,
    db: &mailbox_storage::DbService,
    account_id: Uuid,
    date_groups: &[(mailbox_core::FolderId, Vec<mailbox_core::MessageId>)],
) -> (Vec<mailbox_core::MessageId>, usize) {
    let mut healed = Vec::new();
    let mut leftovers: Vec<mailbox_core::MessageId> = Vec::new();
    let mut scanned: Vec<mailbox_core::FolderId> = Vec::new();
    for (folder_id, ids) in date_groups {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        scanned.push(*folder_id);
        let (healed_ids, unmatched) =
            heal_folder_missing_dates(backend, db.clone(), *folder_id, ids).await;
        healed.extend(healed_ids);
        leftovers.extend(unmatched);
    }
    let failed = if !leftovers.is_empty() && !crate::app_lock_blocks_background_work() {
        let (moved_healed, still_unmatched) =
            heal_missing_dates_account_wide(backend, db.clone(), account_id, &leftovers, &scanned)
                .await;
        healed.extend(moved_healed);
        for message_id in &still_unmatched {
            record_body_failure(db, *message_id, "envelope match failed").await;
        }
        still_unmatched.len()
    } else {
        leftovers.len()
    };
    (healed, failed)
}

/// 缺日期回填：拉取该文件夹全部远端信封，按「规范化主题 + 发件人地址」
/// 唯一匹配本地缺日期邮件，写回 `date_epoch` 并补 `imap_message_uids` 映射
/// （有映射后本轮即可继续拉正文；远端信封无 Date 时仅补映射，靠 MIME 头兜底）。
///
/// 返回 `(有 UID 映射可继续拉正文的 id, 未匹配/失败的 id)`；未匹配项记
/// `BODY:` 失败受 attempts 预算约束，避免每轮白扫。
async fn heal_folder_missing_dates(
    backend: &ImapMailboxBackend,
    db: mailbox_storage::DbService,
    folder_id: mailbox_core::FolderId,
    message_ids: &[mailbox_core::MessageId],
) -> (Vec<mailbox_core::MessageId>, Vec<mailbox_core::MessageId>) {
    let envelopes = match backend.fetch_folder_envelopes(folder_id).await {
        Ok(envelopes) => envelopes,
        Err(error) => {
            let text = error.to_string();
            eprintln!("[triage] envelope heal folder {folder_id} failed: {text}");
            for message_id in message_ids {
                record_body_failure(&db, *message_id, &text).await;
            }
            return (Vec::new(), message_ids.to_vec());
        }
    };
    let (healed, unmatched) =
        apply_envelope_heal(&db, folder_id, message_ids, &envelopes, false).await;
    eprintln!(
        "[triage] envelope heal folder {folder_id}: healed={} unmatched={}",
        healed.len(),
        unmatched.len()
    );
    (healed, unmatched)
}

/// 同账户其余文件夹兜底扫描：本文件夹未命中的缺日期邮件可能被服务端
/// 规则/用户挪走，命中其他文件夹时同时纠正本地 `folder_id`。
async fn heal_missing_dates_account_wide(
    backend: &ImapMailboxBackend,
    db: mailbox_storage::DbService,
    account_id: mailbox_core::AccountId,
    message_ids: &[mailbox_core::MessageId],
    skip_folders: &[mailbox_core::FolderId],
) -> (Vec<mailbox_core::MessageId>, Vec<mailbox_core::MessageId>) {
    let pending = message_ids.to_vec();
    let skip = skip_folders.to_vec();
    let Ok(folders) = db
        .read(move |store| {
            Ok(store
                .list_folders(account_id)?
                .into_iter()
                .filter(|folder| !skip.contains(&folder.id))
                .map(|folder| folder.id)
                .collect::<Vec<_>>())
        })
        .await
    else {
        return (Vec::new(), pending);
    };
    let mut healed = Vec::new();
    let mut remaining = pending;
    for folder_id in folders {
        if remaining.is_empty() || crate::app_lock_blocks_background_work() {
            break;
        }
        let Ok(envelopes) = backend.fetch_folder_envelopes(folder_id).await else {
            continue;
        };
        let (moved, unmatched) =
            apply_envelope_heal(&db, folder_id, &remaining, &envelopes, true).await;
        if !moved.is_empty() {
            eprintln!(
                "[triage] envelope heal folder {folder_id} (moved): healed={}",
                moved.len()
            );
        }
        healed.extend(moved);
        remaining = unmatched;
    }
    (healed, remaining)
}

/// 远端信封 → 规范化匹配键映射；同键多条置 None 表示歧义不匹配。
fn remote_envelope_map(
    envelopes: &[mailbox_backends::ImapEnvelope],
) -> HashMap<String, Option<(u32, Option<i64>)>> {
    let mut remote: HashMap<String, Option<(u32, Option<i64>)>> = HashMap::new();
    for envelope in envelopes {
        let (Some(subject), Some(from)) = (&envelope.subject, &envelope.from_address) else {
            continue;
        };
        let key = envelope_match_key(subject, from);
        match remote.entry(key) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Some((envelope.uid, envelope.date_epoch)));
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                slot.insert(None);
            }
        }
    }
    remote
}

/// 应用匹配：写 `date_epoch`、补 UID 映射；`move_to_folder=true` 时先把本地
/// 行挪到实际所在的远端文件夹。返回 `(有映射可拉正文的, 未匹配/失败的)`。
async fn apply_envelope_heal(
    db: &mailbox_storage::DbService,
    folder_id: mailbox_core::FolderId,
    message_ids: &[mailbox_core::MessageId],
    envelopes: &[mailbox_backends::ImapEnvelope],
    move_to_folder: bool,
) -> (Vec<mailbox_core::MessageId>, Vec<mailbox_core::MessageId>) {
    let remote = remote_envelope_map(envelopes);
    let ids = message_ids.to_vec();
    let outcome = db
        .write(move |store| {
            let folder = store.folder_by_id(folder_id)?;
            let uid_validity = store
                .imap_folder_state(folder.account_id, folder_id)?
                .and_then(|state| state.uid_validity);
            let mut healed = Vec::new();
            let mut unmatched = Vec::new();
            let mut remote = remote;
            for message_id in ids {
                let Ok(envelope) = store.message_envelope(message_id) else {
                    unmatched.push(message_id);
                    continue;
                };
                let key = envelope_match_key(&envelope.subject, &envelope.from.address);
                let Some(candidate) = remote.remove(&key).flatten() else {
                    unmatched.push(message_id);
                    continue;
                };
                let (uid, date_epoch) = candidate;
                // 单条写失败不中断整批（只丢该条）。
                if let Some(epoch) = date_epoch
                    && store.update_message_date_epoch(message_id, epoch).is_err()
                {
                    unmatched.push(message_id);
                    continue;
                }
                if move_to_folder
                    && envelope.folder_id != folder_id
                    && store.move_message_to_folder(message_id, folder_id).is_err()
                {
                    unmatched.push(message_id);
                    continue;
                }
                if let Some(uid_validity) = uid_validity {
                    // 该 UID 可能已映射到另一条本地重复行（历史重复导入）：
                    // 冲突只丢映射不丢已回填的日期，也不中断整批。
                    let mapped = store
                        .upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
                            account_id: envelope.account_id,
                            folder_id,
                            message_id,
                            uid_validity,
                            uid,
                        })
                        .is_ok();
                    if mapped {
                        healed.push(message_id);
                    } else {
                        unmatched.push(message_id);
                    }
                } else {
                    // 无 UIDVALIDITY 不写映射；日期已回填即算完成。
                    unmatched.push(message_id);
                }
            }
            Ok::<_, mailbox_core::AppError>((healed, unmatched))
        })
        .await;
    outcome.unwrap_or_else(|error| {
        eprintln!("[triage] envelope heal folder {folder_id} write failed: {error}");
        (Vec::new(), message_ids.to_vec())
    })
}

/// 信封匹配键：主题折叠空白 + 发件人地址小写。
fn envelope_match_key(subject: &str, from_address: &str) -> String {
    let subject = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}|{}", subject, from_address.trim().to_lowercase())
}

/// 用独立预取 blob 写入候选，只有数据库仍缺完整正文时才发布。
async fn persist_text_body(
    db: &mailbox_storage::DbService,
    blobs: &BlobStore,
    message_id: mailbox_core::MessageId,
    imap_mapping: Option<ImapMessageUid>,
    result: &ImapTextBodyFetch,
) -> Result<BodyPrefetchOutcome, String> {
    if let Some(error) = &result.error {
        eprintln!("[triage] uid {} fetch error: {error}", result.uid);
    }
    let Some(raw) = &result.raw else {
        record_body_failure(
            db,
            message_id,
            result.error.as_deref().unwrap_or("no body data"),
        )
        .await;
        return Ok(BodyPrefetchOutcome::FetchFailed);
    };
    let Some(mapping) = imap_mapping else {
        return Ok(BodyPrefetchOutcome::Superseded);
    };
    let persist_result = async {
        let (body_ref, inflight) = blobs
            .put_prefetched_message_body(message_id, raw)
            .map_err(|error| error.to_string())?;
        let partial = result.partial;
        let has_attachment = result.has_attachment;
        let date_epoch = mime_date_epoch(raw);
        let candidate_ref = body_ref.clone();
        let publication = db
            .write(move |store| {
                store.publish_imap_prefetched_message_body(
                    &mapping,
                    &candidate_ref,
                    partial,
                    has_attachment,
                    date_epoch,
                )
            })
            .await;
        drop(inflight);
        if matches!(&publication, Ok(false)) {
            let _ = blobs.delete_refs(std::slice::from_ref(&body_ref));
        } else if publication.is_err() {
            // 连接异常时只清理数据库确认没有发布的候选。
            let refs = vec![body_ref];
            if let Ok(orphaned) = db
                .read(move |store| store.filter_orphaned_blob_refs(&refs))
                .await
            {
                let _ = blobs.delete_refs(&orphaned);
            }
        }
        publication.map_err(|error| error.to_string())
    }
    .await;
    // 本地落库失败同样记 `BODY:` 失败，受 ≤3 次 / ≥1h 间隔约束防止死循环。
    match persist_result {
        Ok(true) => {
            // 正文到手：让 Jev 由信封级升级为正文级二次评分。
            crate::ai::jev::JEV_WAKE.notify_one();
            Ok(BodyPrefetchOutcome::Published)
        }
        Ok(false) => Ok(BodyPrefetchOutcome::Superseded),
        Err(error) => {
            record_body_failure(db, message_id, &error).await;
            Err(error)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum BodyPrefetchOutcome {
    Published,
    Superseded,
    FetchFailed,
}

/// 单封正文拉取/落库失败：`BODY:` 前缀写入 `message_ai_summaries`，
/// 与 LLM 总结失败区分（各自独立 attempts 预算），尽力而为不传播错误。
async fn record_body_failure(
    db: &mailbox_storage::DbService,
    message_id: mailbox_core::MessageId,
    error: &str,
) {
    let last_error = format!("{}{error}", mailbox_storage::BODY_FAILURE_PREFIX);
    let now = now_epoch_secs();
    let _ = db
        .write(move |store| store.record_message_ai_failure(message_id, &last_error, now))
        .await;
}

/// 从 RFC 822 字节解析 `Date` 头；裸 HTML（`<` 开头）不进 mail-parser。
pub(crate) fn mime_date_epoch(raw: &[u8]) -> Option<i64> {
    if crate::sync_commands::raw_starts_with_html(raw) {
        return None;
    }
    mail_parser::MessageParser::default()
        .parse_headers(raw)?
        .date()
        .map(mail_parser::DateTime::to_timestamp)
}

#[cfg(test)]
#[path = "body_persistence_tests.rs"]
mod body_persistence_tests;

#[cfg(all(test, feature = "pop3-loopback-fixture"))]
#[path = "body_loopback_tests.rs"]
mod body_loopback_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_body_candidates_groups_by_account_in_order() {
        let account_a = Uuid::new_v4();
        let account_b = Uuid::new_v4();
        let folder = Uuid::new_v4();
        let (m1, m2, m3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let m4 = Uuid::new_v4();
        let groups = group_body_candidates(
            vec![
                (m1, account_a, folder),
                (m2, account_b, folder),
                (m3, account_a, folder),
            ],
            vec![(m3, account_a, folder), (m4, account_b, folder)],
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, account_a);
        // m3 已在正文候选中：missing_dates 里的重复项去重，不重复拉取。
        assert_eq!(groups[0].1.body_ids, vec![m1, m3]);
        assert!(groups[0].1.date_groups.is_empty());
        assert_eq!(groups[1].0, account_b);
        // 缺日期候选按文件夹单独分组。
        assert_eq!(groups[1].1.body_ids, vec![m2]);
        assert_eq!(groups[1].1.date_groups, vec![(folder, vec![m4])]);
    }

    #[test]
    fn envelope_match_key_normalizes() {
        assert_eq!(
            envelope_match_key("  Hello   World ", "Alice@Example.COM "),
            "Hello World|alice@example.com"
        );
    }

    #[test]
    fn mime_date_epoch_parses_and_skips_html() {
        let raw = b"Date: Tue, 1 Apr 2025 10:00:00 +0000\r\n\r\nbody";
        assert_eq!(mime_date_epoch(raw), Some(1_743_501_600));
        assert_eq!(mime_date_epoch(b"<html><body>x</body></html>"), None);
        assert_eq!(mime_date_epoch(b"no headers"), None);
    }
}
