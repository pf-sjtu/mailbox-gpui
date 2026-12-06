//! 同步副本查询与本地正文恢复。

use super::{
    AppPaths, BlobStore, MessageBodyRequestDto,
    body_cache::read_cached_render,
    body_preview::{PREVIEW_BLOB_LIMIT, ReaderBodyResult, preview_text, reader_preview},
    build_imap_client,
    creds::infer_server_config,
    load_account, login_username, resolve_imap_credentials_fresh,
    source::raw_headers,
};
use crate::dtos::AppCommandErrorDto;
use mailbox_backends::{
    ImapArchiveCopyLookup, ImapMessageIdLookup, normalize_imap_message_id,
    single_imap_message_id_header,
};
use mailbox_core::{AppError, AppResult, MessageEnvelope};
use mailbox_storage::{ImapLocalArchive, MailboxStore};
use serde::Serialize;
use std::io::Read;
use uuid::Uuid;

const HEADER_LIMIT: usize = 64 * 1024;

#[cfg(test)]
#[path = "archive/restore_tests.rs"]
mod restore_tests;

/// 阅读器归档数据。
#[derive(Serialize)]
pub struct ReaderArchiveDto {
    /// 邮件标识。
    pub message_id: String,
    /// 是否可以查找远端。
    pub can_find_remote: bool,
}

/// 远端副本结果。
#[derive(Serialize)]
pub struct RemoteCopyResult {
    /// 状态。
    pub status: &'static str,
    /// 邮件标识。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<Uuid>,
    /// 账户标识。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    /// 文件夹标识。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<Uuid>,
}

impl RemoteCopyResult {
    fn status(status: &'static str) -> Self {
        Self {
            status,
            message_id: None,
            account_id: None,
            folder_id: None,
        }
    }
}

pub(super) fn render_archive(
    archive: &ImapLocalArchive,
    epoch: u64,
) -> AppResult<ReaderBodyResult> {
    let mut body = None;
    let mut preview = None;
    if let Some(reference) = archive.body_ref.as_deref() {
        let paths = AppPaths::default_paths()?;
        let blobs = BlobStore::open_app_blobs(&paths)?;
        if archive.body_partial {
            if let Ok(raw) = blobs.read_complete_bounded(reference, PREVIEW_BLOB_LIMIT) {
                preview = reader_preview(archive.message_id, preview_text(&raw), 0);
            }
        } else if let Ok(_inflight) = blobs.acquire_inflight_guard(reference) {
            body = read_cached_render(&blobs, archive.message_id, reference, epoch)
                .map_err(|reason| AppError::validation("MESSAGE_BODY_REQUEST_CANCELED", reason))?
                .map(|cached| cached.body.clone());
        }
    }
    Ok(ReaderBodyResult::Archive {
        archive: ReaderArchiveDto {
            message_id: archive.message_id.to_string(),
            can_find_remote: known_uid_validity(archive).is_some()
                && lookup_identity(archive).is_ok_and(|identity| identity.is_some()),
        },
        body,
        preview,
    })
}

fn known_uid_validity(archive: &ImapLocalArchive) -> Option<u64> {
    archive.uid_validity.filter(|validity| *validity > 0)
}

fn message_id_evidence(cached: Option<&[u8]>, stored: Option<&str>) -> Option<String> {
    let stored = stored.and_then(normalize_imap_message_id);
    let Some(bytes) = cached
        .map(|bytes| &bytes[..bytes.len().min(HEADER_LIMIT)])
        .filter(|bytes| raw_headers(bytes).is_some())
    else {
        return stored;
    };
    let from_header = single_imap_message_id_header(bytes)?;
    stored
        .as_ref()
        .is_none_or(|known| *known == from_header)
        .then_some(from_header)
}

fn lookup_identity(archive: &ImapLocalArchive) -> AppResult<Option<String>> {
    let raw = if let Some(reference) = archive
        .body_ref
        .as_deref()
        .filter(|_| !archive.body_partial)
    {
        let paths = AppPaths::default_paths()?;
        let blobs = BlobStore::open_app_blobs(&paths)?;
        match blobs.open_read_stream(reference) {
            Ok(Some(reader)) => {
                let mut bytes = Vec::new();
                reader
                    .take(HEADER_LIMIT as u64)
                    .read_to_end(&mut bytes)
                    .ok()
                    .map(|_| bytes)
            }
            // MBX1 需要整块认证，只在有限预算内解密以识别原始头。
            Ok(None) => {
                let Ok(bytes) = blobs.read_complete_bounded(reference, HEADER_LIMIT) else {
                    return Ok(None);
                };
                Some(bytes)
            }
            Err(_) => None,
        }
    } else {
        None
    };
    Ok(message_id_evidence(
        raw.as_deref(),
        archive.rfc_message_id.as_deref(),
    ))
}

/// 定位可用于恢复正文的远端邮件副本。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回结构化业务错误。
pub async fn message_find_remote_copy(
    request: MessageBodyRequestDto,
) -> Result<RemoteCopyResult, AppCommandErrorDto> {
    remote_copy(&request.message_id, false)
        .await
        .map_err(AppCommandErrorDto::from_app_error)
}

/// 从已验证的远端副本恢复邮件。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回结构化业务错误。
pub async fn message_restore_remote_copy(
    request: MessageBodyRequestDto,
) -> Result<RemoteCopyResult, AppCommandErrorDto> {
    remote_copy(&request.message_id, true)
        .await
        .map_err(AppCommandErrorDto::from_app_error)
}

async fn remote_copy(message_id: &str, restore: bool) -> AppResult<RemoteCopyResult> {
    crate::network_policy::require_network_access()?;
    let epoch = super::body_cache::current_epoch();
    ensure_active(epoch)?;
    let id = Uuid::parse_str(message_id)
        .map_err(|_| AppError::validation("INVALID_MESSAGE_ID", "邮件标识无效"))?;
    let db = crate::database::service()?;
    let Some(archive) = db.read(move |store| store.imap_local_archive(id)).await? else {
        return Ok(RemoteCopyResult::status("unavailable"));
    };
    let Some(validity) = known_uid_validity(&archive) else {
        return Ok(RemoteCopyResult::status("unavailable"));
    };
    let for_header = archive.clone();
    let Some(identity) = tokio::task::spawn_blocking(move || lookup_identity(&for_header))
        .await
        .map_err(|_| unavailable())??
    else {
        return Ok(RemoteCopyResult::status("unavailable"));
    };
    let foreground = crate::runtime::acquire_foreground(archive.account_id)
        .await
        .map_err(|_| unavailable())?;
    ensure_active(epoch)?;
    let expected = archive.clone();
    let (account, client, username) = db
        .read(move |store| {
            require_current_archive(store, &expected)?;
            let account = load_account(store, expected.account_id).map_err(|_| unavailable())?;
            let config = match store.account_server_config(account.id)? {
                Some(config) => config,
                None => infer_server_config(&account).map_err(|_| unavailable())?,
            };
            let client =
                build_imap_client(account.id, &config, store).map_err(|_| unavailable())?;
            let username = login_username(&account, &config);
            Ok((account, client, username))
        })
        .await?;
    let credentials = tokio::task::spawn_blocking(move || {
        resolve_imap_credentials_fresh(account.id, &account).map_err(|_| unavailable())
    })
    .await
    .map_err(|_| unavailable())??;
    ensure_active(epoch)?;
    if restore {
        let result = client
            .find_archive_copy_checked(
                &username,
                &credentials.secret,
                &archive.folder_path,
                credentials.secret_kind,
                validity,
                &identity,
            )
            .await?;
        drop(foreground);
        ensure_active(epoch)?;
        let outcome = db
            .write(move |store| {
                ensure_active(epoch)?;
                restore_result(store, &archive, validity, result)
            })
            .await?;
        ensure_active(epoch)?;
        return Ok(outcome);
    }
    let result = client
        .find_uid_by_message_id_checked(
            &username,
            &credentials.secret,
            &archive.folder_path,
            credentials.secret_kind,
            validity,
            &identity,
        )
        .await?;
    drop(foreground);
    ensure_active(epoch)?;
    let outcome = db
        .read(move |store| lookup_result(store, &archive, result, &identity))
        .await?;
    ensure_active(epoch)?;
    Ok(outcome)
}

fn restore_result(
    store: &MailboxStore,
    archive: &ImapLocalArchive,
    validity: u64,
    result: ImapArchiveCopyLookup,
) -> AppResult<RemoteCopyResult> {
    require_current_archive(store, archive)?;
    let envelope = match result {
        ImapArchiveCopyLookup::Missing => return Ok(RemoteCopyResult::status("missing")),
        ImapArchiveCopyLookup::Ambiguous => return Ok(RemoteCopyResult::status("ambiguous")),
        ImapArchiveCopyLookup::Unique(envelope) => envelope,
    };
    let copy = mailbox_sync::imap::envelope_ingest(
        archive.account_id,
        archive.folder_id,
        validity,
        &envelope,
    );
    let restored = store.commit_imap_archive_copy(archive, &copy)?;
    Ok(found_copy(&store.message_envelope(restored)?))
}

fn require_current_archive(store: &MailboxStore, expected: &ImapLocalArchive) -> AppResult<()> {
    if store.imap_local_archive(expected.message_id)?.as_ref() == Some(expected) {
        return Ok(());
    }
    Err(AppError::validation(
        "IMAP_ARCHIVE_CHANGED",
        "本地档案或文件夹已变化，请重新打开邮件",
    ))
}

fn lookup_result(
    store: &MailboxStore,
    archive: &ImapLocalArchive,
    result: ImapMessageIdLookup,
    identity: &str,
) -> AppResult<RemoteCopyResult> {
    require_current_archive(store, archive)?;
    let uid = match result {
        ImapMessageIdLookup::Missing => return Ok(RemoteCopyResult::status("missing")),
        ImapMessageIdLookup::Ambiguous => return Ok(RemoteCopyResult::status("ambiguous")),
        ImapMessageIdLookup::Unique(uid) => uid,
    };
    let Some((owner, owner_identity)) = store.imap_verified_copy_owner(archive, uid)? else {
        return Ok(RemoteCopyResult::status("server_only"));
    };
    if owner_identity
        .as_deref()
        .and_then(normalize_imap_message_id)
        .as_deref()
        != Some(identity)
    {
        return Ok(RemoteCopyResult::status("server_only"));
    }
    Ok(found_copy(&store.message_envelope(owner)?))
}

fn found_copy(envelope: &MessageEnvelope) -> RemoteCopyResult {
    RemoteCopyResult {
        status: "found",
        message_id: Some(envelope.id),
        account_id: Some(envelope.account_id),
        folder_id: Some(envelope.folder_id),
    }
}

fn ensure_active(epoch: u64) -> AppResult<()> {
    ensure_unlocked()?;
    super::body_cache::ensure_current(epoch)
        .map_err(|message| AppError::validation("IMAP_ARCHIVE_REQUEST_CANCELED", message))
}

fn unavailable() -> AppError {
    AppError::validation(
        "IMAP_ARCHIVE_UNAVAILABLE",
        "无法查找远端副本，请检查账户连接",
    )
}

fn ensure_unlocked() -> AppResult<()> {
    crate::require_app_unlocked()
        .map_err(|_| AppError::validation("APP_LOCKED", "请解锁后查找邮件"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_identity_is_used_only_when_a_complete_header_does_not_contradict_it() {
        let valid = b"From: sender@example.test\r\nMessage-ID: <Exact@example.test>\r\n\r\nbody";
        let duplicate =
            b"Message-ID: <Exact@example.test>\r\nMessage-ID: <Exact@example.test>\r\n\r\nbody";
        assert_eq!(
            message_id_evidence(Some(valid), None).as_deref(),
            Some("<Exact@example.test>")
        );
        assert!(message_id_evidence(Some(valid), Some("<different@example.test>")).is_none());
        assert!(message_id_evidence(Some(duplicate), Some("<Exact@example.test>")).is_none());
        assert!(message_id_evidence(Some(b"<html>legacy body</html>"), None).is_none());
        assert_eq!(
            message_id_evidence(None, Some("Exact@example.test")).as_deref(),
            Some("<Exact@example.test>")
        );
    }
}
