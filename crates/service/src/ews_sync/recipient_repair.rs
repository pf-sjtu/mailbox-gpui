use super::{Duration, EmailAddress, EwsAuth, EwsClient, Uuid};
use mailbox_core::{AppPaths, AppResult};
use mailbox_storage::{BlobStore, DbService, EwsRecipientRepairCandidate, MailboxStore};
use std::io::Read;
use std::sync::{Arc, atomic::Ordering};
use std::time::Instant;

const BATCH_SIZE: u32 = 16;
const HEADER_LIMIT: u64 = 64 * 1024;
const AUTHENTICATION_LIMIT: u64 = 2 * 1024 * 1024;
const REMOTE_BUDGET: Duration = Duration::from_secs(3);
pub(super) const BUDGET: Duration = Duration::from_secs(4);

#[derive(Clone)]
struct RepairRun {
    deadline: Instant,
    lock_epoch: Option<u64>,
    job: Option<Arc<crate::runtime::JobControl>>,
}

impl RepairRun {
    fn new(budget: Duration) -> Self {
        Self {
            deadline: Instant::now() + budget,
            lock_epoch: crate::system::model_lock_epoch(),
            job: crate::runtime::CURRENT_JOB.try_with(Arc::clone).ok(),
        }
    }

    fn stop_requested(&self) -> bool {
        Instant::now() >= self.deadline
            || self
                .job
                .as_ref()
                .is_some_and(|job| job.cancelled.load(Ordering::Acquire))
    }

    fn check(&self) -> AppResult<()> {
        if self.stop_requested()
            || self.lock_epoch.is_none()
            || self.lock_epoch != crate::system::model_lock_epoch()
        {
            return Err(repair_cancelled());
        }
        Ok(())
    }

    fn check_policy(&self) -> AppResult<()> {
        if crate::app_lock_blocks_background_work() {
            return Err(repair_cancelled());
        }
        self.check()
    }
}

fn repair_cancelled() -> mailbox_core::AppError {
    mailbox_core::AppError::validation(
        "EWS_RECIPIENT_REPAIR_CANCELLED",
        "Exchange 收件人修复已暂停",
    )
}

fn extract_headers(raw: &[u8]) -> String {
    if crate::sync_commands::raw_starts_with_html(raw) {
        return String::new();
    }
    let end = raw
        .windows(4)
        .position(|part| part == b"\r\n\r\n")
        .map(|index| index + 4)
        .or_else(|| {
            raw.windows(2)
                .position(|part| part == b"\n\n")
                .map(|index| index + 2)
        });
    end.and_then(|end| mail_parser::MessageParser::default().parse(&raw[..end]))
        .as_ref()
        .map_or_else(String::new, crate::sync_commands::to_cc_addresses)
}

fn cached_recipients(
    blobs: &BlobStore,
    candidate: &EwsRecipientRepairCandidate,
    run: &RepairRun,
) -> String {
    let mut bytes = Vec::new();
    if let Ok(Some(reader)) =
        blobs.open_verified_read_stream(&candidate.body_ref, AUTHENTICATION_LIMIT, &mut || {
            run.check()
        })
        && reader.take(HEADER_LIMIT).read_to_end(&mut bytes).is_ok()
    {
        return extract_headers(&bytes);
    }
    String::new()
}

fn labels(items: &[EmailAddress]) -> String {
    items
        .iter()
        .flat_map(|item| [item.display_name.as_deref(), Some(item.address.as_str())])
        .flatten()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn repair_locally_cached_recipients(database: &DbService) -> AppResult<usize> {
    let run = RepairRun::new(Duration::from_secs(2));
    run.check_policy()?;
    let accounts = database.read_blocking(MailboxStore::list_accounts)?;
    let mut accounts = accounts
        .into_iter()
        .filter(|account| account.protocol == mailbox_core::ProtocolKind::Exchange);
    let Some(first) = accounts.next() else {
        return Ok(0);
    };
    let blobs = BlobStore::open_app_blobs(&AppPaths::default_paths()?)?;
    let mut updated = 0;
    for account in std::iter::once(first).chain(accounts) {
        let id = account.id;
        for _ in 0..32 {
            if run.check_policy().is_err() {
                return Ok(updated);
            }
            let Some(batch) = database.read_blocking(move |store| {
                store.next_ews_recipient_repair(id, BATCH_SIZE, true)
            })?
            else {
                break;
            };
            let mut recipients = Vec::with_capacity(batch.messages.len());
            for candidate in &batch.messages {
                if run.check().is_err() {
                    return Ok(updated);
                }
                recipients.push(cached_recipients(&blobs, candidate, &run));
            }
            let done = batch.messages.is_empty();
            if run.check_policy().is_err() {
                return Ok(updated);
            }
            let pending_write = run.clone();
            updated += database.write_blocking(move |store| {
                pending_write.check()?;
                store.commit_ews_recipient_repair(&batch, &recipients, true)
            })?;
            if done {
                break;
            }
        }
    }
    Ok(updated)
}

pub(super) async fn repair_batch(
    account: Uuid,
    database: &DbService,
    client: &EwsClient,
    auth: &EwsAuth,
) -> AppResult<()> {
    let run = RepairRun::new(BUDGET);
    run.check_policy()?;
    let Some(batch) = database
        .read(move |store| store.next_ews_recipient_repair(account, BATCH_SIZE, false))
        .await?
    else {
        return Ok(());
    };
    let pending_read = run.clone();
    let (batch, mut recipients) = tokio::task::spawn_blocking(move || {
        pending_read.check()?;
        let mut recipients = Vec::with_capacity(batch.messages.len());
        if !batch.messages.is_empty() {
            let blobs = BlobStore::open_app_blobs(&AppPaths::default_paths()?)?;
            for candidate in &batch.messages {
                pending_read.check()?;
                recipients.push(cached_recipients(&blobs, candidate, &pending_read));
            }
        }
        Ok::<_, mailbox_core::AppError>((batch, recipients))
    })
    .await
    .map_err(|_| {
        mailbox_core::AppError::validation("EWS_RECIPIENT_REPAIR_WORKER", "缓存读取失败")
    })??;
    let pending: Vec<_> = batch
        .messages
        .iter()
        .zip(&recipients)
        .filter(|(_, value)| value.is_empty())
        .map(|(candidate, _)| candidate.item_id.clone())
        .collect();
    let mut advance = true;
    if !pending.is_empty() {
        run.check_policy()?;
        crate::runtime::diagnostic_stage(account, "ews_recipient_repair_fetch");
        match tokio::time::timeout(REMOTE_BUDGET, client.get_item_recipients(auth, &pending)).await
        {
            Ok(Ok(remote)) => {
                for (candidate, value) in batch.messages.iter().zip(&mut recipients) {
                    if value.is_empty() {
                        if let Some(addresses) = remote.get(&candidate.item_id) {
                            *value = labels(addresses);
                        } else {
                            advance = false;
                        }
                    }
                }
            }
            _ => advance = false,
        }
    }
    run.check_policy()?;
    if advance || recipients.iter().any(|value| !value.is_empty()) {
        database
            .write(move |store| {
                run.check()?;
                store.commit_ews_recipient_repair(&batch, &recipients, advance)
            })
            .await?;
        crate::runtime::diagnostic_stage(account, "ews_recipient_repair_commit");
    }
    if advance {
        Ok(())
    } else {
        Err(mailbox_core::AppError::validation(
            "EWS_RECIPIENT_REPAIR_DEFERRED",
            "远端地址补取将在后续同步继续",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_repair_has_no_budget_for_detached_work() {
        let repair = RepairRun {
            deadline: Instant::now(),
            lock_epoch: None,
            job: None,
        };
        assert!(repair.stop_requested());
    }

    #[test]
    fn cancelled_sync_is_visible_to_detached_repair_worker() {
        let job = Arc::new(crate::runtime::JobControl {
            id: Uuid::new_v4(),
            cancelled: std::sync::atomic::AtomicBool::new(false),
            changed: tokio::sync::Notify::new(),
        });
        let repair = RepairRun {
            deadline: Instant::now() + BUDGET,
            lock_epoch: None,
            job: Some(Arc::clone(&job)),
        };
        assert!(!repair.stop_requested());
        job.cancelled.store(true, Ordering::Release);
        assert!(
            std::thread::spawn(move || repair.stop_requested())
                .join()
                .unwrap()
        );
    }

    #[test]
    fn cached_headers_include_only_complete_visible_addresses() {
        let headers = b"To: Visible <to@example.test>\r\nCc: cc@example.test\r\nBcc: hidden@example.test\r\n\r\nBody";
        assert_eq!(
            extract_headers(headers),
            "Visible to@example.test\x1ecc@example.test"
        );
        assert!(extract_headers(b"To: truncated@example.test\r\n").is_empty());
        assert!(extract_headers(b"<html>\n\nTo: fake@example.test\n\n</html>").is_empty());
    }
}
