use super::parse::{looks_like_html, parse_rfc822, strip_html_to_text};
use super::{
    AppPaths, Arc, BlobStore, ImapBackendAuth, ImapMailboxBackend, MailboxStore, MessageBodyDto,
    MessageBodyRequestDto, Mutex, ProtocolKind, Uuid,
    archive::{ReaderArchiveDto, render_archive},
    body::{
        ensure_body_request, imap_full_body_unavailable, load_body_inner, persist_imap_full_body,
        render_fetched_body, try_cached_body,
    },
    body_cache,
    body_requests::{BodyRequest, foreground_for_body},
    build_imap_client, load_account, load_or_infer_server_config, login_username,
    resolve_imap_credentials_fresh, run_blocking,
};
use crate::dtos::AppCommandErrorDto;
use mailbox_backends::ImapTextBodyFetch;
use mailbox_core::{AppError, AppResult, ImapMessageUid};
use mailbox_storage::ImapLocalArchive;
use std::borrow::Cow;

// 小邮件全量读取通常更快。阈值以完整 RFC822 字节计，包含 MIME 编码。
const MIN_LIGHT_BODY_WIRE_SIZE: u64 = 1024 * 1024;
pub(super) const PREVIEW_BLOB_LIMIT: usize = 3 * 1024 * 1024;
const PREVIEW_TEXT_LIMIT: usize = 32 * 1024;

/// 邮件正文预览数据。
#[derive(Debug, serde::Serialize)]
pub struct MessageBodyPreviewDto {
    /// 邮件标识。
    pub message_id: String,
    /// 文本。
    pub text: String,
    /// 是否完整正文不可用。
    pub full_body_unavailable: bool,
}

/// 阅读器正文查询结果。
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReaderBodyResult {
    /// 正文。
    Body {
        /// 正文。
        body: MessageBodyDto,
    },
    /// 预览。
    Preview {
        /// 预览。
        preview: MessageBodyPreviewDto,
    },
    /// 归档。
    Archive {
        /// 归档。
        archive: ReaderArchiveDto,
        /// 正文。
        body: Option<MessageBodyDto>,
        /// 预览。
        preview: Option<MessageBodyPreviewDto>,
    },
}

enum ReaderPlan {
    Archive(ImapLocalArchive),
    Adaptive {
        account_id: Uuid,
        wire_size: Option<u64>,
    },
    Full,
}

/// 阅读器入口。已缓存完整正文直接使用，未知或较大的 IMAP 邮件先获取结构和大小。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_open_reader(
    request: MessageBodyRequestDto,
) -> Result<ReaderBodyResult, String> {
    message_open_reader_with_progress(request, |_| {}).await
}

/// 打开阅读器，并在按需修复开始时交付已有正文。
///
/// # Errors
/// 应用锁定、请求校验或底层读取失败时返回错误字符串。
pub async fn message_open_reader_with_progress(
    request: MessageBodyRequestDto,
    repair_started: impl FnOnce(Option<MessageBodyDto>) + Send + 'static,
) -> Result<ReaderBodyResult, String> {
    let epoch = body_cache::current_epoch();
    crate::require_app_unlocked()?;
    let message_id = Uuid::parse_str(&request.message_id).map_err(|error| error.to_string())?;
    let mut pending = request.request_id.map(BodyRequest::register).transpose()?;
    run_blocking(move || async move {
        if let Some(request) = pending.as_mut() {
            request.check()?;
        }
        let db = crate::database::service().map_err(|error| error.to_string())?;
        let plan = db
            .read(move |store| {
                if let Some(archive) = store.imap_local_archive(message_id)? {
                    return Ok(ReaderPlan::Archive(archive));
                }
                Ok(light_body_plan(store, message_id)?.map_or(
                    ReaderPlan::Full,
                    |(account_id, wire_size)| ReaderPlan::Adaptive {
                        account_id,
                        wire_size,
                    },
                ))
            })
            .await
            .map_err(|error| error.to_string())?;
        match plan {
            ReaderPlan::Archive(archive) => {
                ensure_preview_unlocked().map_err(|error| error.to_string())?;
                let output = render_archive(&archive, epoch).map_err(|error| error.to_string())?;
                if let Some(request) = pending.as_mut() {
                    request.check()?;
                }
                body_cache::ensure_current(epoch)?;
                return Ok(output);
            }
            ReaderPlan::Adaptive {
                account_id,
                wire_size,
            } => {
                if let Some(output) =
                    open_adaptive_body(message_id, account_id, wire_size, pending.as_mut(), epoch)
                        .await?
                {
                    if let Some(request) = pending.as_mut() {
                        request.check()?;
                    }
                    body_cache::ensure_current(epoch)?;
                    return Ok(output);
                }
            }
            ReaderPlan::Full => {}
        }
        load_body_inner(message_id, pending, epoch, Some(Box::new(repair_started)))
            .await
            .map(|body| ReaderBodyResult::Body { body })
    })
    .await
}

fn should_open_light_body(wire_size: Option<u64>) -> bool {
    wire_size.is_none_or(|size| size >= MIN_LIGHT_BODY_WIRE_SIZE)
}

fn light_body_plan(
    store: &MailboxStore,
    message_id: Uuid,
) -> AppResult<Option<(Uuid, Option<u64>)>> {
    Ok(store
        .imap_message_wire_metadata(message_id)?
        .filter(|(_, size)| should_open_light_body(*size)))
}

pub(super) fn reader_preview(
    message_id: Uuid,
    text: Option<String>,
    wire_size: u64,
) -> Option<MessageBodyPreviewDto> {
    let full_body_unavailable = imap_full_body_unavailable(wire_size);
    if text.is_none() && !full_body_unavailable {
        return None;
    }
    Some(MessageBodyPreviewDto {
        message_id: message_id.to_string(),
        text: text.unwrap_or_default(),
        full_body_unavailable,
    })
}

async fn open_adaptive_body(
    message_id: Uuid,
    account_id: Uuid,
    initial_wire_size: Option<u64>,
    mut pending: Option<&mut BodyRequest>,
    epoch: u64,
) -> Result<Option<ReaderBodyResult>, String> {
    ensure_body_request(epoch, pending.as_deref_mut())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
    if let Some(body) =
        try_cached_body(db, &blobs, message_id, epoch, pending.as_deref_mut()).await?
    {
        return Ok(Some(ReaderBodyResult::Body { body }));
    }
    if let Some(preview) = load_preview(message_id)
        .await
        .map_err(|error| error.to_string())?
    {
        return Ok(Some(ReaderBodyResult::Preview { preview }));
    }

    let foreground = foreground_for_body(account_id, pending.as_deref_mut()).await?;
    ensure_body_request(epoch, pending.as_deref_mut())?;
    if let Some(body) =
        try_cached_body(db, &blobs, message_id, epoch, pending.as_deref_mut()).await?
    {
        return Ok(Some(ReaderBodyResult::Body { body }));
    }
    let store = MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?;
    let (current_account, current_wire_size) = store
        .imap_message_wire_metadata(message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(reader_mapping_changed)?;
    if current_account != account_id {
        return Err(reader_mapping_changed());
    }
    // 等待许可期间可能已从另一条会话得知是一封小邮件。此时尚未发起网络读取。
    if !should_open_light_body(current_wire_size) {
        return Ok(None);
    }
    if let Some(text) = store
        .cached_imap_partial_body_ref(message_id)
        .map_err(|error| error.to_string())?
        .as_deref()
        .and_then(|reference| read_cached_preview(&blobs, reference))
    {
        return Ok(reader_preview(
            message_id,
            Some(text),
            current_wire_size.unwrap_or_default(),
        )
        .map(|preview| ReaderBodyResult::Preview { preview }));
    }

    let store = Arc::new(Mutex::new(store));
    let (mapping, fetched) =
        fetch_adaptive_body(&store, message_id, account_id, pending.as_deref_mut()).await?;
    ensure_body_request(epoch, pending.as_deref_mut())?;
    if let Some(size) = fetched
        .wire_size
        .filter(|size| Some(*size) != current_wire_size)
    {
        record_reader_wire_size(db, mapping.clone(), size).await?;
    }
    let wire_size = fetched.wire_size.or(current_wire_size);
    let allow_legacy_full_retry = initial_wire_size.is_some() && current_wire_size.is_some();

    if !fetched.partial
        && let Some(raw) = fetched.raw.as_deref()
    {
        ensure_body_request(epoch, pending.as_deref_mut())?;
        persist_imap_full_body(&blobs, &store, &mapping, raw)?;
        drop(foreground);
        let body = render_fetched_body(&store, message_id, raw, epoch, pending)?;
        return Ok(Some(ReaderBodyResult::Body { body }));
    }

    let Some((raw, text)) = fetched
        .raw
        .as_deref()
        .filter(|raw| fetched.partial && raw.len() <= PREVIEW_BLOB_LIMIT)
        .and_then(|raw| preview_text(raw).map(|text| (raw, text)))
    else {
        return Ok(preview_after_adaptive_fetch(
            message_id,
            None,
            wire_size,
            allow_legacy_full_retry,
        ));
    };
    ensure_body_request(epoch, pending.as_deref_mut())?;
    let published = publish_light_body(db, &blobs, mapping, raw, fetched.has_attachment).await?;
    drop(foreground);
    ensure_body_request(epoch, pending.as_deref_mut())?;
    if published {
        return Ok(preview_after_adaptive_fetch(
            message_id,
            Some(text),
            wire_size,
            allow_legacy_full_retry,
        ));
    }
    try_cached_body(db, &blobs, message_id, epoch, pending)
        .await?
        .map(|body| Some(ReaderBodyResult::Body { body }))
        .ok_or_else(reader_mapping_changed)
}

fn preview_after_adaptive_fetch(
    message_id: Uuid,
    text: Option<String>,
    wire_size: Option<u64>,
    allow_legacy_full_retry: bool,
) -> Option<ReaderBodyResult> {
    // 旧消息尺寸未知时，暂无预览也需要保留显式加载入口，不能自动启动第二次下载。
    let text = text.or_else(|| (!allow_legacy_full_retry).then(String::new));
    reader_preview(message_id, text, wire_size.unwrap_or_default())
        .map(|preview| ReaderBodyResult::Preview { preview })
}

async fn record_reader_wire_size(
    db: &mailbox_storage::DbService,
    mapping: ImapMessageUid,
    size: u64,
) -> Result<(), String> {
    if !db
        .write(move |store| store.record_verified_imap_wire_size(&mapping, size))
        .await
        .map_err(|error| error.to_string())?
    {
        return Err(reader_mapping_changed());
    }
    Ok(())
}

async fn fetch_adaptive_body(
    store: &Arc<Mutex<MailboxStore>>,
    message_id: Uuid,
    account_id: Uuid,
    pending: Option<&mut BodyRequest>,
) -> Result<(ImapMessageUid, ImapTextBodyFetch), String> {
    let (account, config, client) = {
        let store = store.lock().map_err(|error| error.to_string())?;
        let account = load_account(&store, account_id)?;
        if account.protocol != ProtocolKind::ImapSmtp {
            return Err(reader_mapping_changed());
        }
        let config = load_or_infer_server_config(&store, &account)?;
        let client = build_imap_client(account_id, &config, &store)?;
        (account, config, client)
    };
    let credentials = resolve_imap_credentials_fresh(account_id, &account)?;
    let backend = ImapMailboxBackend::new(
        account_id,
        Arc::clone(store),
        Arc::new(client),
        ImapBackendAuth {
            username: login_username(&account, &config),
            secret: credentials.secret,
            secret_kind: credentials.secret_kind,
        },
    );
    let completion = async {
        backend
            .fetch_text_bodies_with_mapping(&[message_id])
            .await
            .map_err(|error| error.to_string())
    };
    let rows = if let Some(request) = pending {
        request.run_until_cancelled(completion).await?
    } else {
        completion.await?
    };
    rows.into_iter()
        .find_map(|(id, mapping, body)| (id == message_id).then_some((mapping?, body)))
        .ok_or_else(reader_mapping_changed)
}

fn reader_mapping_changed() -> String {
    "IMAP_BODY_MAPPING_CHANGED_REQUIRES_RESYNC: 邮件位置或文件夹版本已更新，请先重新同步文件夹。"
        .to_owned()
}

async fn publish_light_body(
    db: &mailbox_storage::DbService,
    blobs: &BlobStore,
    mapping: mailbox_core::ImapMessageUid,
    raw: &[u8],
    has_attachment: bool,
) -> Result<bool, String> {
    let (reference, inflight) = blobs
        .put_prefetched_message_body(mapping.message_id, raw)
        .map_err(|error| error.to_string())?;
    let candidate = reference.clone();
    let published = db
        .write(move |store| {
            store.publish_imap_prefetched_message_body(
                &mapping,
                &candidate,
                true,
                has_attachment,
                None,
            )
        })
        .await;
    drop(inflight);
    if !matches!(published, Ok(true)) {
        let references = db
            .read(move |store| store.filter_orphaned_blob_refs(&[reference]))
            .await;
        if let Ok(references) = references {
            let _ = blobs.delete_refs(&references);
        }
    }
    published.map_err(|error| error.to_string())
}

/// 只读已缓存的 IMAP 轻正文，供阅读器在完整正文加载期间显示纯文本。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回结构化业务错误。
pub async fn message_get_body_preview(
    message_id: Uuid,
) -> Result<Option<MessageBodyPreviewDto>, AppCommandErrorDto> {
    load_preview(message_id)
        .await
        .map_err(AppCommandErrorDto::from_app_error)
}

async fn load_preview(message_id: Uuid) -> AppResult<Option<MessageBodyPreviewDto>> {
    ensure_preview_unlocked()?;
    let db = crate::database::service()?;
    let Some((reference, wire_size)) = db
        .read(move |store| {
            let Some(reference) = store.cached_imap_partial_body_ref(message_id)? else {
                return Ok(None);
            };
            Ok(Some((
                reference,
                store
                    .imap_message_wire_size(message_id)?
                    .unwrap_or_default(),
            )))
        })
        .await?
    else {
        return Ok(None);
    };
    let preview = crate::platform::spawn_blocking(move || {
        ensure_preview_unlocked()?;
        let blobs = BlobStore::open_app_blobs(&AppPaths::default_paths()?)?;
        Ok::<_, AppError>(read_cached_preview(&blobs, &reference))
    })
    .await
    .map_err(|_| AppError::validation("BODY_PREVIEW_TASK_FAILED", "正文预览读取被中断"))??;
    ensure_preview_unlocked()?;
    Ok(preview.and_then(|text| reader_preview(message_id, Some(text), wire_size)))
}

fn ensure_preview_unlocked() -> AppResult<()> {
    crate::require_app_unlocked()
        .map_err(|_| AppError::validation("APP_LOCKED", "请解锁后查看正文"))
}

fn read_cached_preview(blobs: &BlobStore, reference: &str) -> Option<String> {
    let _inflight = blobs.acquire_inflight_guard(reference).ok()?;
    let raw = blobs
        .read_complete_bounded(reference, PREVIEW_BLOB_LIMIT)
        .ok()?;
    preview_text(&raw)
}

pub(super) fn preview_text(raw: &[u8]) -> Option<String> {
    let parsed = parse_rfc822(raw)?;
    let mut text = parsed.body_text(0)?;
    if looks_like_html(&text) {
        text = Cow::Owned(strip_html_to_text(&text));
    }
    bounded_preview_text(&text)
}

fn bounded_preview_text(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.len() <= PREVIEW_TEXT_LIMIT {
        return Some(text.to_owned());
    }
    let end = text.floor_char_boundary(PREVIEW_TEXT_LIMIT - '…'.len_utf8());
    Some(format!("{}…", text[..end].trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_large_sizes_use_the_existing_adaptive_session() {
        assert!(should_open_light_body(Some(1_048_576)));
        assert!(!should_open_light_body(Some(1_048_575)));
        assert!(should_open_light_body(None));
    }

    #[test]
    fn unresolved_size_keeps_manual_full_body_available_without_automatic_retry() {
        let id = Uuid::new_v4();
        let Some(ReaderBodyResult::Preview { preview }) =
            preview_after_adaptive_fetch(id, None, None, false)
        else {
            panic!("未知大小必须保留预览界面的手动操作");
        };
        assert!(preview.text.is_empty());
        assert!(!preview.full_body_unavailable);
        assert!(preview_after_adaptive_fetch(id, None, Some(1_048_576), true).is_none());
        let Some(ReaderBodyResult::Preview { preview }) =
            preview_after_adaptive_fetch(id, None, Some(1 << 32), false)
        else {
            panic!("超限邮件必须保留附件入口");
        };
        assert!(preview.full_body_unavailable);
    }

    #[test]
    fn keeps_oversized_mail_accessible_without_falling_back_to_full_fetch() {
        let message_id = Uuid::new_v4();
        let size = 1_u64 << 32;
        let preview = reader_preview(message_id, None, size).unwrap();
        assert_eq!(preview.message_id, message_id.to_string());
        assert!(preview.full_body_unavailable && preview.text.is_empty());
        let preview = reader_preview(message_id, Some("text".into()), size).unwrap();
        assert!(preview.full_body_unavailable);
        assert_eq!(preview.text, "text");
        assert!(reader_preview(message_id, None, 1_048_576).is_none());
        let buffer_limit = 512 * 1024 * 1024;
        assert!(reader_preview(message_id, None, buffer_limit).is_some());
        assert!(reader_preview(message_id, None, buffer_limit - 1).is_none());
    }

    #[test]
    fn cached_preview_reads_text_without_mime_headers_or_attachment_payload() {
        let root = tempfile::tempdir().unwrap();
        let blobs = BlobStore::open(root.path()).unwrap();
        let raw = b"Subject: hidden header\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body><p>Visible preview</p></body></html>\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=sample.bin\r\n\r\nsecret attachment bytes\r\n--x--\r\n";
        let cached = blobs.put_message_body(Uuid::new_v4(), raw).unwrap();
        assert_eq!(
            read_cached_preview(&blobs, &cached).as_deref(),
            Some("Visible preview")
        );
    }

    #[test]
    fn cached_preview_skips_evictions_and_over_limit_blobs() {
        let root = tempfile::tempdir().unwrap();
        let blobs = BlobStore::open(root.path()).unwrap();
        let raw = vec![b'a'; PREVIEW_BLOB_LIMIT + 1];
        let cached = blobs.put_message_body(Uuid::new_v4(), &raw).unwrap();
        assert!(read_cached_preview(&blobs, &cached).is_none());
        assert!(read_cached_preview(&blobs, "messages/missing/body.emlpart").is_none());
    }

    #[test]
    fn preview_output_is_bounded_at_a_unicode_boundary() {
        let long = "邮".repeat(PREVIEW_TEXT_LIMIT);
        let preview = bounded_preview_text(&long).unwrap();
        assert!(preview.len() <= PREVIEW_TEXT_LIMIT && preview.ends_with('…'));
        assert!(bounded_preview_text("\n\t").is_none());
    }
}
