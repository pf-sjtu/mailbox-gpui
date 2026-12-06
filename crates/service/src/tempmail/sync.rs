use super::*;
use super::{archive_identity, sent_archive};
use mailbox_core::{AppError, Timer};
use std::time::Duration;

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

/// 同步已 pin 的 `TempEmail` 账户：收件箱 + 发件箱 → 本地 Inbox/Sent。
///
/// 性能要点（实测 `fixture-address` @ cf-mail-api）：
/// - `/api/mails?limit=50` 含全文 raw，单页约 1.2MB / 4–9s；limit=20 约 160KB / 1–3s。
/// - keyring JWT 过期时先 401，再强制 admin `show_password` 刷新后重试一次。
#[allow(
    clippy::too_many_lines,
    reason = "prepare、网络、受限 blob 准备和 DbService commit 四阶段需连续展示以审计跨 await 边界"
)]
pub(crate) async fn sync_temp_email_account(
    account_id: Uuid,
) -> Result<(usize, usize, Option<String>), String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let database = crate::database::service().map_err(|error| error.to_string())?;
    let account = database
        .read(move |store| {
            store
                .list_accounts()?
                .into_iter()
                .find(|item| item.id == account_id)
                .ok_or_else(|| mailbox_core::AppError::NotFound {
                    code: "TEMPMAIL_ACCOUNT_NOT_FOUND".to_owned(),
                    message: "account not found".to_owned(),
                })
        })
        .await
        .map_err(|error| error.to_string())?;
    if account.protocol != ProtocolKind::TempEmail {
        return Err("not a temp email account".to_owned());
    }
    // temp_addresses 的 id 可能等于 account_id（pin 时用同一 uuid），否则按邮箱匹配。
    let account_email = account.email.clone();
    let temp_address = database
        .read(move |store| {
            store
                .list_temp_addresses()?
                .into_iter()
                .find(|item| {
                    item.id == account_id || item.address.eq_ignore_ascii_case(&account_email)
                })
                .ok_or_else(|| mailbox_core::AppError::NotFound {
                    code: "TEMPMAIL_ADDRESS_NOT_FOUND".to_owned(),
                    message: "temp address record not found for pinned account".to_owned(),
                })
        })
        .await
        .map_err(|error| error.to_string())?;
    let temp_address_id = temp_address.id;
    let base = resolve_tempmail_worker_base_url(None)?;
    let client = temp_mail_network_client(base)?;
    let jwt_timer = Timer::start();
    let jwt_result = temp_mail_jwt_or_admin(temp_address_id, &client).await;
    jwt_timer.record("sync.tempmail.jwt", jwt_result.is_ok());
    let mut jwt = jwt_result?;
    let (inbox, sent) = database
        .write(move |store| {
            ensure_temp_mail_folders(store, account_id)
                .map_err(|error| mailbox_core::AppError::validation("TEMPMAIL_FOLDER", error))
        })
        .await
        .map_err(|error| error.to_string())?;

    let inbox_inserted =
        sync_temp_inbox(database, &paths, &client, &mut jwt, temp_address_id, &inbox).await?;
    let sent_result = sync_temp_sent(
        database,
        &paths,
        &client,
        &jwt,
        &account.email,
        temp_address_id,
        &sent,
    )
    .await;
    let (sent_inserted, sent_error) = match sent_result {
        Ok(count) => (count, None),
        Err(error) => (0, Some(error)),
    };
    Ok((inbox_inserted, sent_inserted, sent_error))
}

async fn persist_temp_sent_page(
    database: &mailbox_storage::DbService,
    paths: &AppPaths,
    account_email: String,
    temp_address_id: Uuid,
    sent: &Folder,
    sent_mails: Vec<mailbox_backends::tempmail::TempMailSentMessage>,
) -> Result<usize, String> {
    if sent_mails.is_empty() {
        return Ok(0);
    }
    let (account_id, folder_id) = (sent.account_id, sent.id);
    let remote_ids: Vec<_> = sent_mails.iter().map(|mail| mail.id).collect();
    let legacy = database
        .read(move |store| {
            remote_ids
                .into_iter()
                .map(|id| {
                    archive_identity::legacy_mail(
                        store,
                        temp_mail_sent_message_id(account_id, temp_address_id, id),
                    )
                })
                .collect::<mailbox_core::AppResult<Vec<_>>>()
        })
        .await
        .map_err(|error| error.to_string())?;
    let blob_paths = paths.clone();
    let prepared_sent = tokio::task::spawn_blocking(move || {
        let blobs = BlobStore::open_app_blobs(&blob_paths).map_err(|error| error.to_string())?;
        let target = sent_archive::SentArchiveTarget {
            account_id,
            folder_id,
            temp_address_id,
            account_email: &account_email,
        };
        sent_mails
            .iter()
            .zip(&legacy)
            .map(|(mail, previous)| {
                target
                    .prepare(&blobs, mail, previous.as_ref())
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|error| error.to_string())??;
    database
        .write(move |store| {
            let mut inserted = 0;
            for prepared in prepared_sent {
                inserted += usize::from(prepared.commit(store)?);
            }
            Ok(inserted)
        })
        .await
        .map_err(|error| error.to_string())
}

const INBOX_STATE: &str = "tempmail-inbox";
const SENT_STATE: &str = "tempmail-sent";
const INBOX_PAGES_PER_RUN: usize = 8;
const SENT_PAGES_PER_RUN: usize = 4;

#[derive(Default, serde::Deserialize, serde::Serialize)]
struct MailScan {
    #[serde(default)]
    initialized: bool,
    watermark: Option<i64>,
    watermark_version: Option<Uuid>,
    candidate: Option<i64>,
    candidate_version: Option<Uuid>,
    offset: u32,
    anchor: Option<i64>,
    anchor_version: Option<Uuid>,
    previous_probe_offset: Option<u32>,
}

impl MailScan {
    fn next_offset(&self) -> u32 {
        self.offset.saturating_sub(u32::from(self.anchor.is_some()))
    }

    fn restart_unversioned_anchor(&mut self) {
        if self.anchor.is_some() && self.anchor_version.is_none() {
            self.offset = 0;
            self.anchor = None;
            self.candidate = None;
            self.candidate_version = None;
            self.previous_probe_offset = None;
        }
    }

    fn continue_probe(&mut self, requested: u32, target: u32) {
        let next = self
            .previous_probe_offset
            .filter(|previous| {
                previous.abs_diff(requested) > 1
                    && previous.cmp(&requested) == target.cmp(&requested)
            })
            .map_or(target, |previous| previous.midpoint(requested));
        // 探测方向反转时取两次请求的中点，避免因页间增删反复跳回同一页。
        self.previous_probe_offset = Some(requested);
        self.offset = next.saturating_add(1);
    }

    /// None 表示本页未覆盖锚点，需要按重叠窗口继续查找。
    fn take_page<T>(
        &mut self,
        mails: &mut Vec<T>,
        limit: u32,
        id: impl Fn(&T) -> i64,
        version: impl Fn(&T) -> Option<Uuid>,
    ) -> Result<Option<bool>, String> {
        let offset = self.next_offset();
        let page_len = u32::try_from(mails.len()).map_err(|error| error.to_string())?;
        if mails.windows(2).any(|pair| id(&pair[0]) <= id(&pair[1])) {
            return Err("临时邮箱邮件列表未按 ID 降序排列，无法安全推进游标".to_owned());
        }
        if let Some(anchor) = self.anchor {
            match mails.iter().position(|mail| id(mail) == anchor) {
                Some(index) => {
                    let same = self.anchor_version.is_none()
                        || version(&mails[index]) == self.anchor_version;
                    mails.drain(..index + usize::from(same));
                }
                None if offset > 0 && mails.first().is_none_or(|first| id(first) < anchor) => {
                    // 页首已越过锚点，前方可能还有未保存的旧信。左移一页并保留交叠。
                    let step = limit.saturating_sub(1).max(1);
                    self.continue_probe(offset, offset.saturating_sub(step));
                    return Ok(None);
                }
                None if page_len >= limit && mails.last().is_some_and(|last| id(last) > anchor) => {
                    self.continue_probe(
                        offset,
                        offset.saturating_add(page_len.saturating_sub(1).max(1)),
                    );
                    return Ok(None);
                }
                // 页内跨过已删除锚点、回探至首页，或已到只有较新邮件的尾页。
                None => mails.retain(|mail| id(mail) < anchor),
            }
        }
        self.previous_probe_offset = None;
        if self.candidate.is_none()
            && let Some(first) = mails.first()
        {
            self.candidate = Some(id(first));
            self.candidate_version = version(first);
        }
        let mut complete = page_len < limit;
        if let Some(watermark) = self.watermark {
            let boundary = match self.watermark_version {
                Some(expected) => mails
                    .iter()
                    .position(|mail| id(mail) == watermark && version(mail) == Some(expected)),
                None => mails
                    .iter()
                    .position(|mail| id(mail) <= watermark && version(mail).is_none()),
            };
            if let Some(boundary) = boundary {
                complete = true;
                mails.truncate(boundary);
            }
        }
        if complete {
            self.initialized = true;
            if let Some(candidate) = self.candidate.take() {
                self.watermark = Some(candidate);
                self.watermark_version = self.candidate_version.take();
            }
            self.offset = 0;
            self.anchor = None;
            self.anchor_version = None;
        } else {
            self.offset = offset.saturating_add(page_len);
            if let Some(last) = mails.last() {
                self.anchor = Some(id(last));
                self.anchor_version = version(last);
            }
        }
        Ok(Some(complete))
    }
}

async fn sync_temp_sent(
    database: &mailbox_storage::DbService,
    paths: &AppPaths,
    client: &mailbox_backends::tempmail::TempMailClient,
    jwt: &str,
    account_email: &str,
    temp_address_id: Uuid,
    sent: &Folder,
) -> Result<usize, String> {
    let (account_id, folder_id) = (sent.account_id, sent.id);
    let stored = database
        .read(move |store| store.protocol_folder_sync_state(account_id, folder_id, SENT_STATE))
        .await
        .map_err(|error| error.to_string())?;
    let mut scan: MailScan = stored
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    scan.restart_unversioned_anchor();
    let mut inserted = 0;
    for _ in 0..SENT_PAGES_PER_RUN {
        if crate::runtime::cancelled() {
            return Err("RUNTIME_CANCELLED".to_owned());
        }
        let page_timer = Timer::start();
        let page = client
            .sendbox(jwt, TEMP_MAIL_DEFAULT_MAIL_LIMIT, scan.next_offset())
            .await;
        page_timer.record("sync.tempmail.sent_page", page.is_ok());
        let mut mails = page.map_err(|error| error.to_string())?;
        if scan.watermark_version.is_none()
            && let Some(boundary) = mails
                .iter()
                .find(|mail| Some(mail.id) == scan.watermark && mail.content.is_some())
        {
            scan.watermark_version = match_legacy_sent_checkpoint(
                database,
                paths,
                temp_mail_sent_message_id(account_id, temp_address_id, boundary.id),
                account_email,
                boundary,
            )
            .await?;
        }
        let complete = scan.take_page(
            &mut mails,
            TEMP_MAIL_DEFAULT_MAIL_LIMIT,
            |mail| mail.id,
            |mail| Some(sent_archive::version(mail)),
        )?;
        if complete.is_some() {
            inserted += persist_temp_sent_page(
                database,
                paths,
                account_email.to_owned(),
                temp_address_id,
                sent,
                mails,
            )
            .await?;
        }
        let state = serde_json::to_string(&scan).map_err(|error| error.to_string())?;
        database
            .write(move |store| {
                store.set_protocol_folder_sync_state(account_id, folder_id, SENT_STATE, &state)
            })
            .await
            .map_err(|error| error.to_string())?;
        if complete == Some(true) {
            break;
        }
    }
    Ok(inserted)
}

async fn match_legacy_sent_checkpoint(
    database: &mailbox_storage::DbService,
    paths: &AppPaths,
    legacy_id: Uuid,
    account_email: &str,
    mail: &mailbox_backends::tempmail::TempMailSentMessage,
) -> Result<Option<Uuid>, String> {
    let legacy = database
        .read(move |store| archive_identity::legacy_mail(store, legacy_id))
        .await
        .map_err(|error| error.to_string())?;
    let Some(legacy) = legacy else {
        return Ok(None);
    };
    let paths = paths.clone();
    let account_email = account_email.to_owned();
    let mail = mail.clone();
    tokio::task::spawn_blocking(move || {
        let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
        Ok(
            sent_archive::matches_legacy_checkpoint(&blobs, &legacy, &account_email, &mail)
                .then(|| sent_archive::version(&mail)),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[test]
fn temp_page_revalidates_anchor_after_arrivals_and_deletion() {
    let mut scan = MailScan {
        watermark: Some(30),
        ..MailScan::default()
    };
    let mut first: Vec<_> = (41..=60).rev().collect();
    let limit = TEMP_MAIL_DEFAULT_MAIL_LIMIT;
    assert_eq!(
        scan.take_page(&mut first, limit, |id| *id, |_| None)
            .unwrap(),
        Some(false)
    );
    assert_eq!(scan.next_offset(), 19);
    assert_eq!(scan.watermark, Some(30));

    // 两封新信推后分页，仍按上一页末封定位，不能跳过次页旧信。
    let mut second: Vec<_> = (24..=43).rev().collect();
    assert_eq!(
        scan.take_page(&mut second, limit, |id| *id, |_| None)
            .unwrap(),
        Some(true)
    );
    assert_eq!(second, (31..=40).rev().collect::<Vec<_>>());
    assert_eq!(scan.watermark, Some(60));

    let mut newer: Vec<_> = (81..=100).rev().collect();
    assert_eq!(
        scan.take_page(&mut newer, limit, |id| *id, |_| None)
            .unwrap(),
        Some(false)
    );
    let mut anchor_removed: Vec<_> = (61..=80).rev().collect();
    assert_eq!(
        scan.take_page(&mut anchor_removed, limit, |id| *id, |_| None)
            .unwrap(),
        None
    );
    assert_eq!(scan.next_offset(), 0);
    assert_eq!(scan.watermark, Some(60));
}

#[test]
fn temp_page_rewinds_only_one_page_to_cross_a_deleted_deep_anchor() {
    let mut scan = MailScan {
        offset: 120,
        anchor: Some(81),
        candidate: Some(200),
        ..MailScan::default()
    };
    let mut after_gap: Vec<_> = (61..=80).rev().collect();
    assert_eq!(scan.next_offset(), 119);
    assert_eq!(
        scan.take_page(&mut after_gap, 20, |id| *id, |_| None)
            .unwrap(),
        None
    );
    assert_eq!(scan.next_offset(), 100);
    assert_eq!(scan.candidate, Some(200));

    let mut covering_gap: Vec<_> = (82..=100).rev().chain([80]).collect();
    assert_eq!(
        scan.take_page(&mut covering_gap, 20, |id| *id, |_| None)
            .unwrap(),
        Some(false)
    );
    assert_eq!(covering_gap, vec![80]);
    assert_eq!(scan.anchor, Some(80));
    assert_eq!(scan.next_offset(), 119);
}

#[test]
fn temp_page_realigns_under_alternating_single_insert_and_delete() {
    let version = |id: &u64| Some(Uuid::from_u128(u128::from(*id)));
    let mut scan = MailScan {
        offset: 120,
        anchor: Some(81),
        anchor_version: version(&81),
        candidate: Some(200),
        candidate_version: version(&200),
        ..MailScan::default()
    };
    let mut processed = Vec::new();
    let mut offsets = Vec::new();
    for last in [200, 201, 200, 201, 200, 201] {
        let offset = scan.next_offset();
        offsets.push(offset);
        let mut page: Vec<_> = (82..=last)
            .rev()
            .chain((1..=80).rev())
            .skip(offset as usize)
            .take(20)
            .collect();
        if scan
            .take_page(&mut page, 20, |id| i64::try_from(*id).unwrap(), version)
            .unwrap()
            .is_some()
        {
            processed = page;
            break;
        }
        scan = serde_json::from_str(&serde_json::to_string(&scan).unwrap()).unwrap();
    }

    assert_eq!(processed.first(), Some(&80), "probe offsets: {offsets:?}");
    assert_eq!(offsets, [119, 100, 109]);
    assert!(processed.iter().all(|id| *id < 81));
    assert_eq!(scan.candidate, Some(200));
}

struct InboxPageRetry {
    limit: u32,
    refreshed: bool,
    retried: bool,
}

async fn read_inbox_page(
    client: &mailbox_backends::tempmail::TempMailClient,
    jwt: &mut String,
    temp_address_id: Uuid,
    offset: u32,
    retry: &mut InboxPageRetry,
) -> Result<Vec<mailbox_backends::tempmail::TempMailMessage>, String> {
    loop {
        if crate::runtime::cancelled() {
            return Err("RUNTIME_CANCELLED".to_owned());
        }
        let page_timer = Timer::start();
        let page = client.list_mails(jwt, retry.limit, offset).await;
        page_timer.record("sync.tempmail.inbox_page", page.is_ok());
        match page {
            Ok(mails) => return Ok(mails),
            Err(AppError::Auth { .. }) if !retry.refreshed => {
                if crate::runtime::cancelled() {
                    return Err("RUNTIME_CANCELLED".to_owned());
                }
                retry.refreshed = true;
                let refresh_timer = Timer::start();
                let refresh = temp_mail_jwt_force_admin(temp_address_id, client).await;
                refresh_timer.record("sync.tempmail.jwt_refresh", refresh.is_ok());
                *jwt = refresh?;
            }
            Err(AppError::Network {
                code,
                retryable: true,
                ..
            }) if !retry.retried => {
                // 响应体中断时减小本轮负载，仍从当前锚点读取。
                retry.retried = true;
                if matches!(
                    code.as_str(),
                    "TEMPMAIL_INBOX_BODY_TIMEOUT" | "TEMPMAIL_INBOX_BODY_READ_FAILED"
                ) {
                    retry.limit = TEMP_MAIL_DEFAULT_MAIL_LIMIT / 2;
                }
                mailbox_core::record_operation(
                    "sync.tempmail.inbox_retry_scheduled",
                    Duration::ZERO,
                    true,
                );
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

async fn sync_temp_inbox(
    database: &mailbox_storage::DbService,
    paths: &AppPaths,
    client: &mailbox_backends::tempmail::TempMailClient,
    jwt: &mut String,
    temp_address_id: Uuid,
    inbox: &Folder,
) -> Result<usize, String> {
    let (account_id, folder_id) = (inbox.account_id, inbox.id);
    let (stored, is_new_delivery) = database
        .read(move |store| {
            Ok((
                store.protocol_folder_sync_state(account_id, folder_id, INBOX_STATE)?,
                store.folder_delivery_baseline_ready(account_id, folder_id)?,
            ))
        })
        .await
        .map_err(|error| error.to_string())?;
    let mut scan: MailScan = stored
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    // 升级后的首次补扫可能包含旧版首批之外的历史未读。
    let is_new_delivery = is_new_delivery && scan.initialized;
    let legacy_replay_limit = scan.watermark.filter(|_| scan.watermark_version.is_none());
    scan.restart_unversioned_anchor();
    let mut inserted = 0;
    let mut retry = InboxPageRetry {
        limit: TEMP_MAIL_DEFAULT_MAIL_LIMIT,
        refreshed: false,
        retried: false,
    };
    // 以小页获取 MIME，逐页提交。用重叠锚点与有限回探校正并发插入或删除后的 offset。
    for _ in 0..INBOX_PAGES_PER_RUN {
        let mut mails =
            read_inbox_page(client, jwt, temp_address_id, scan.next_offset(), &mut retry).await?;
        if scan.watermark_version.is_none()
            && let Some(boundary) = mails
                .iter()
                .find(|mail| Some(mail.id) == scan.watermark && !mail.raw.is_empty())
        {
            scan.watermark_version = match_legacy_inbox_checkpoint(
                database,
                paths,
                inbox.account_id,
                temp_address_id,
                boundary,
            )
            .await?;
        }
        let complete = scan.take_page(
            &mut mails,
            retry.limit,
            |mail| mail.id,
            |mail| Some(archive_identity::inbox_version(mail)),
        )?;
        if crate::runtime::cancelled() {
            return Err("RUNTIME_CANCELLED".to_owned());
        }
        if complete.is_some() {
            inserted += persist_temp_inbox_page(
                database,
                paths.clone(),
                temp_address_id,
                inbox.clone(),
                mails,
                is_new_delivery,
                legacy_replay_limit,
            )
            .await?;
        }
        let complete = complete == Some(true);
        let encoded = serde_json::to_string(&scan).map_err(|error| error.to_string())?;
        database
            .write(move |store| {
                if complete {
                    store.mark_folder_delivery_baseline(account_id, folder_id)?;
                }
                store.set_protocol_folder_sync_state(account_id, folder_id, INBOX_STATE, &encoded)
            })
            .await
            .map_err(|error| error.to_string())?;
        if complete {
            break;
        }
    }
    Ok(inserted)
}

async fn match_legacy_inbox_checkpoint(
    database: &mailbox_storage::DbService,
    paths: &AppPaths,
    account_id: Uuid,
    temp_address_id: Uuid,
    mail: &mailbox_backends::tempmail::TempMailMessage,
) -> Result<Option<Uuid>, String> {
    let legacy_id = temp_mail_message_id(account_id, temp_address_id, mail.id);
    let legacy = database
        .read(move |store| archive_identity::legacy_mail(store, legacy_id))
        .await
        .map_err(|error| error.to_string())?;
    let Some(legacy) = legacy else {
        return Ok(None);
    };
    let paths = paths.clone();
    let mail = mail.clone();
    tokio::task::spawn_blocking(move || {
        let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
        let (id, has_body) =
            archive_identity::inbox_identity(&blobs, legacy_id, Some(legacy), &mail);
        Ok((id == legacy_id && has_body).then(|| archive_identity::inbox_version(&mail)))
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn persist_temp_inbox_page(
    database: &mailbox_storage::DbService,
    paths: AppPaths,
    temp_address_id: Uuid,
    inbox: Folder,
    mails: Vec<mailbox_backends::tempmail::TempMailMessage>,
    is_new_delivery: bool,
    legacy_replay_limit: Option<i64>,
) -> Result<usize, String> {
    if mails.is_empty() {
        return Ok(0);
    }
    let account_id = inbox.account_id;
    let legacy_ids: Vec<_> = mails
        .iter()
        .map(|mail| temp_mail_message_id(account_id, temp_address_id, mail.id))
        .collect();
    let legacy = database
        .read(move |store| {
            legacy_ids
                .into_iter()
                .map(|id| Ok((id, archive_identity::legacy_mail(store, id)?)))
                .collect::<mailbox_core::AppResult<Vec<_>>>()
        })
        .await
        .map_err(|error| error.to_string())?;
    let blob_paths = paths;
    let prepared_inbox = tokio::task::spawn_blocking(move || {
        let blobs = BlobStore::open_app_blobs(&blob_paths).map_err(|error| error.to_string())?;
        mails
            .into_iter()
            .zip(legacy)
            .map(|(mail, (legacy_id, previous))| {
                let (message_id, has_body) =
                    archive_identity::inbox_identity(&blobs, legacy_id, previous, &mail);
                let notify =
                    is_new_delivery && legacy_replay_limit.is_none_or(|cutoff| mail.id > cutoff);
                let date_epoch = temp_mail_date_epoch(&mail);
                let (text, _) = parse_temp_mail_body(&mail.raw);
                let snippet = if text.trim().is_empty() {
                    mail.subject.chars().take(220).collect()
                } else {
                    text.chars().take(220).collect()
                };
                let envelope = MessageEnvelope {
                    id: message_id,
                    account_id,
                    folder_id: inbox.id,
                    from: parse_from_address(&mail.source),
                    subject: mail.subject,
                    snippet,
                    seen: false,
                    flagged: false,
                    pinned: false,
                    has_attachment: false,
                    date_epoch,
                    thread_id: None,
                    rfc_message_id: None,
                    in_reply_to: None,
                    snoozed_until_epoch: None,
                    category_bucket: None,
                    sub_kind: None,
                    extracted_code: None,
                    is_vip: false,
                };
                let body_ref = (!has_body && !mail.raw.is_empty())
                    .then(|| blobs.put_message_body(message_id, mail.raw.as_bytes()))
                    .transpose()
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((envelope, body_ref, notify))
            })
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|error| error.to_string())??;
    database
        .write(move |store| {
            let mut inserted = 0;
            for (envelope, body_ref, notify) in prepared_inbox {
                if store.message_envelope(envelope.id).is_err() {
                    store.insert_message_envelope_with_delivery(&envelope, notify)?;
                    inserted += 1;
                }
                if let Some(body_ref) = body_ref
                    && store.message_body_ref(envelope.id)?.is_none()
                {
                    store.set_message_body_ref(envelope.id, &body_ref)?;
                }
            }
            Ok(inserted)
        })
        .await
        .map_err(|error| error.to_string())
}
