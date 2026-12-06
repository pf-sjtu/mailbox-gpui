use super::{app_lock_blocks_background_work, model_lock_epoch};
use mail_parser::MimeHeaders as _;
use mailbox_core::{AppError, AppPaths, AppResult};
use mailbox_storage::{BlobStore, CachedSearchPositions, DbService, truncate_index_body};
use std::{io::Read as _, sync::Mutex, time::Duration};

const CACHE_LIMIT: u64 = 16 * 1024 * 1024;

pub(super) fn rebuild(db: &DbService) -> Result<(), String> {
    static REBUILD: Mutex<()> = Mutex::new(());
    let _guard = REBUILD.lock().map_err(|error| error.to_string())?;
    let mut blobs = None;
    let epoch = model_lock_epoch();
    while check_unlocked(epoch).is_ok() {
        let Some(batch) = db
            .read_blocking(|store| store.next_search_position_batch(16))
            .map_err(|error| error.to_string())?
        else {
            crate::maintenance::wake_maintenance();
            break;
        };
        let mut cached = Vec::with_capacity(batch.messages.len());
        for (_, reference) in &batch.messages {
            if check_unlocked(epoch).is_err() {
                return Ok(());
            }
            let Some(reference) = reference
                .as_deref()
                .filter(|id| !id.starts_with("ews-item:"))
            else {
                cached.push(CachedSearchPositions::default());
                continue;
            };
            if blobs.is_none() {
                let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
                blobs = Some(BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?);
            }
            cached.push(
                blobs
                    .as_ref()
                    .and_then(|blobs| recover(blobs, reference, &mut || check_unlocked(epoch)))
                    .unwrap_or_default(),
            );
        }
        let processed = db
            .write_blocking(move |store| {
                if check_unlocked(epoch).is_err() {
                    return Ok(0);
                }
                store.commit_search_position_batch(&batch, &cached)
            })
            .map_err(|error| error.to_string())?;
        // 批次间释放写队列，永久游标也允许随时退出进程。
        std::thread::sleep(if processed == 0 {
            Duration::from_secs(1)
        } else {
            Duration::from_millis(100)
        });
    }
    Ok(())
}

pub(crate) fn repair_damaged_search_documents(
    db: &DbService,
    paths: &AppPaths,
) -> Result<(), String> {
    let epoch = model_lock_epoch();
    if check_unlocked(epoch).is_err() {
        return Ok(());
    }
    let candidates = db
        .read_blocking(|store| store.damaged_search_documents(16))
        .map_err(|error| error.to_string())?;
    let blobs = candidates
        .iter()
        .any(|candidate| candidate.body_ref.is_some())
        .then(|| BlobStore::open_app_blobs(paths).ok())
        .flatten();
    let mut first_error = None;
    for candidate in candidates {
        if check_unlocked(epoch).is_err() {
            break;
        }
        let mut check = || check_unlocked(epoch);
        let cached = candidate
            .body_ref
            .as_deref()
            .zip(blobs.as_ref())
            .and_then(|(reference, blobs)| recover(blobs, reference, &mut check))
            .unwrap_or_default();
        let repaired = db.write_blocking(move |store| {
            if check_unlocked(epoch).is_ok() {
                store.repair_damaged_search_document(&candidate, &cached)?;
            }
            Ok(())
        });
        if let Err(error) = repaired {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), |error| Err(error.to_string()))
}

fn check_unlocked(epoch: Option<u64>) -> AppResult<()> {
    if app_lock_blocks_background_work() || epoch.is_none() || epoch != model_lock_epoch() {
        return Err(AppError::validation("APP_LOCKED", "索引修复已暂停"));
    }
    Ok(())
}

fn recover(
    blobs: &BlobStore,
    reference: &str,
    check: &mut dyn FnMut() -> AppResult<()>,
) -> Option<CachedSearchPositions> {
    check().ok()?;
    let reader = blobs
        .open_verified_read_stream(reference, CACHE_LIMIT, check)
        .ok()??;
    let mut raw = Vec::new();
    reader.take(CACHE_LIMIT + 1).read_to_end(&mut raw).ok()?;
    if raw.len() as u64 > CACHE_LIMIT {
        return None;
    }
    cached_positions(&raw)
}

fn cached_positions(raw: &[u8]) -> Option<CachedSearchPositions> {
    use crate::sync_commands::{parse_plain_message, raw_starts_with_html, to_cc_addresses};
    if raw_starts_with_html(raw) {
        return Some(CachedSearchPositions {
            body: Some(truncate_index_body(&parse_plain_message(raw)).to_owned()),
            ..CachedSearchPositions::default()
        });
    }
    let message = mail_parser::MessageParser::default().parse(raw)?;
    let body = message
        .body_text(0)
        .map(|text| truncate_index_body(&text).to_owned());
    let attachment_names = mailbox_storage::join_search_values(
        message
            .attachments()
            .map(|part| part.attachment_name().unwrap_or("attachment")),
    );
    Some(CachedSearchPositions {
        body,
        recipients: Some(to_cc_addresses(&message)),
        attachment_names: Some(attachment_names),
    })
}

#[cfg(test)]
mod tests {
    use super::{BlobStore, recover};

    #[test]
    fn round10_cached_mime_supplies_body_recipient_and_attachment_positions() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = BlobStore::open(dir.path()).unwrap();
        let mime = concat!(
            "From: Test <sender@example.test>\r\n",
            "To: Ops Team <ops@example.test>, March Review <march@example.test>\r\n",
            "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=fixture\r\n\r\n",
            "--fixture\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nstatus old status pending retry retry\r\n",
            "--fixture\r\nContent-Type: text/plain; name=\"report.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"report.pdf\"\r\n\r\nattachment\r\n",
            "--fixture\r\nContent-Type: text/plain; name=\"March.xlsx\"\r\n",
            "Content-Disposition: attachment; filename=\"March.xlsx\"\r\n\r\nattachment\r\n",
            "--fixture--\r\n",
        );
        let id = uuid::Uuid::new_v4();
        let reference = blobs.put_message_body(id, mime.as_bytes()).unwrap();
        let recovered = recover(&blobs, &reference, &mut || Ok(())).unwrap();
        assert!(
            recovered
                .body
                .unwrap()
                .contains("status old status pending retry retry")
        );
        assert_eq!(
            recovered.recipients.as_deref(),
            Some("Ops Team ops@example.test\x1eMarch Review march@example.test")
        );
        assert_eq!(
            recovered.attachment_names.as_deref(),
            Some("report.pdf\x1eMarch.xlsx")
        );
        assert!(
            recover(&blobs, &reference, &mut || {
                Err(mailbox_core::AppError::validation("APP_LOCKED", "fixture"))
            })
            .is_none()
        );
    }
}
