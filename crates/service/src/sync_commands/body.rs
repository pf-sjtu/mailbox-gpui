use super::body_cache;
use super::body_requests::{BodyRequest, foreground_for_body};
use super::ews_charset::{RepairStarted, repair_if_needed};
use super::parse::{
    has_cid_reference, parse_rfc822, render_message, reply_headers, threading_headers,
    to_cc_addresses,
};
use super::*;
use mailbox_backends::{
    MailBackend, Pop3Backend, Pop3BackendAuth, Pop3Client, Pop3ConnectionConfig,
};
use mailbox_core::ImapMessageUid;
use mailbox_storage::{CompleteBodyState, DbService};
use std::fmt::Write as _;

pub(super) fn imap_full_body_unavailable(wire_size: u64) -> bool {
    wire_size >= mailbox_backends::imap::IMAP_FULL_BODY_BUFFER_LIMIT
}

/// 读取邮件正文：命中本地缓存直接返回，否则按需下载、缓存并解析 MIME。
///
/// # Errors
///
/// 当邮件不存在、账户/凭据缺失、网络拉取失败或本地写入失败时返回错误字符串。
pub async fn message_get_body(request: MessageBodyRequestDto) -> Result<MessageBodyDto, String> {
    let epoch = body_cache::current_epoch();
    crate::require_app_unlocked()?;
    let message_id = Uuid::parse_str(&request.message_id).map_err(|error| error.to_string())?;
    let pending = request.request_id.map(BodyRequest::register).transpose()?;
    run_blocking(move || load_body_inner(message_id, pending, epoch, None)).await
}

/// 读取取消正文。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn message_cancel_body(request_id: Uuid) -> Result<(), String> {
    body_requests::cancel(request_id)
}

pub(super) struct BodyReadContext<'a> {
    pub message_id: Uuid,
    pub epoch: u64,
    pub db: &'a DbService,
    pub blobs: &'a BlobStore,
    pub paths: &'a AppPaths,
}

pub(super) async fn load_body_inner(
    message_id: Uuid,
    mut pending: Option<BodyRequest>,
    epoch: u64,
    repair_started: Option<RepairStarted>,
) -> Result<MessageBodyDto, String> {
    ensure_body_request(epoch, pending.as_mut())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let context = BodyReadContext {
        message_id,
        epoch,
        db,
        blobs: &blobs,
        paths: &paths,
    };
    let current = complete_body_state(db, message_id).await?;
    let account_id = current.account_id;

    // 已缓存正文命中时不为本次读取打开新写连接，也不等待网络许可。
    let cached =
        read_cached_body(db, &blobs, message_id, &current, epoch, pending.as_mut()).await?;
    if let Some(started) = repair_started
        && let Some(body) = repair_if_needed(
            &context,
            &current,
            cached.as_ref(),
            pending.as_mut(),
            started,
        )
        .await?
    {
        return Ok(body);
    }
    let cached = match cached {
        Some(body) if !needs_ews_mime(&current, &body) => return Ok(body),
        fallback => fallback,
    };
    if let Err(error) = crate::network_policy::require_network_access_str() {
        return cached.ok_or(error);
    }

    // 等待前台许可期间，同封旧请求可能已把正文写入本地。
    let foreground = foreground_for_body(account_id, pending.as_mut()).await?;
    ensure_body_request(epoch, pending.as_mut())?;
    let fresh = complete_body_state(db, message_id).await?;
    let cached = if cached.is_some() && fresh.reference == current.reference {
        cached
    } else {
        read_cached_body(db, &blobs, message_id, &fresh, epoch, pending.as_mut()).await?
    };
    let cached = match cached {
        Some(body) if !needs_ews_mime(&fresh, &body) => return Ok(body),
        fallback => fallback,
    };
    let store = Arc::new(Mutex::new(
        MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?,
    ));
    if let Some(item_id) = ews_read_item_id(&fresh) {
        return load_ews_body_or_cached(
            &context,
            item_id,
            &fresh,
            cached.is_some(),
            &store,
            pending.as_mut(),
        )
        .await;
    }

    let account = account_for_uncached_body(&store, account_id, message_id)?;
    let download = download_body(
        message_id,
        &account,
        &store,
        db,
        resolve_imap_credentials_fresh,
    );
    let DownloadedBody { raw, imap_mapping } = if let Some(request) = pending.as_mut() {
        request.run_until_cancelled(download).await?
    } else {
        download.await?
    };
    ensure_body_request(epoch, pending.as_mut())?;

    persist_full_body(&blobs, &store, message_id, &raw, imap_mapping.as_ref())?;
    drop(foreground);
    render_fetched_body(&store, message_id, &raw, epoch, pending.as_mut())
}

fn account_for_uncached_body(
    store: &Mutex<MailboxStore>,
    account_id: Uuid,
    message_id: Uuid,
) -> Result<Account, String> {
    let guard = store.lock().map_err(|error| error.to_string())?;
    let account = load_account(&guard, account_id)?;
    // TempEmail 无 IMAP：正文必须在 pin/sync 时写入 blob；缺失则明确报错。
    if account.protocol == ProtocolKind::TempEmail {
        return Err(
            "temp email body not cached; re-pin the address or re-open from temp mail workspace"
                .to_owned(),
        );
    }
    if account.protocol == ProtocolKind::Exchange {
        return Err(
            "Exchange 邮件缺少 EWS ItemId 引用；请对该账户执行「立即同步」后再打开。".to_owned(),
        );
    }
    if account.protocol == ProtocolKind::ImapSmtp
        && guard
            .imap_message_wire_size(message_id)
            .map_err(|error| error.to_string())?
            .is_some_and(imap_full_body_unavailable)
    {
        return Err(
            "IMAP_FULL_BODY_TOO_LARGE: 邮件超过完整下载上限，可在预览中单独查看和下载支持的附件。"
                .to_owned(),
        );
    }
    Ok(account)
}

async fn load_ews_body_or_cached(
    context: &BodyReadContext<'_>,
    item_id: &str,
    state: &CompleteBodyState,
    has_cached: bool,
    store: &Arc<Mutex<MailboxStore>>,
    mut pending: Option<&mut BodyRequest>,
) -> Result<MessageBodyDto, String> {
    let BodyReadContext {
        message_id,
        epoch,
        db,
        blobs,
        ..
    } = *context;
    let download = load_ews_body(message_id, item_id, state, has_cached, store, blobs);
    let body = if let Some(request) = pending.as_deref_mut() {
        request.run_until_cancelled(download).await
    } else {
        download.await
    };
    ensure_body_request(epoch, pending.as_deref_mut())?;
    match body {
        Err(error) if has_cached || error == EWS_BODY_MAPPING_CHANGED => {
            try_cached_body(db, blobs, message_id, epoch, pending)
                .await?
                .ok_or(error)
        }
        result => result,
    }
}

pub(super) fn render_fetched_body(
    store: &Mutex<MailboxStore>,
    message_id: Uuid,
    raw: &[u8],
    epoch: u64,
    pending: Option<&mut BodyRequest>,
) -> Result<MessageBodyDto, String> {
    // 同一份 MIME 解析结果供日期、会话、正文渲染和全文索引使用。
    let parsed = parse_rfc822(raw);
    if let Some(parsed) = parsed.as_ref() {
        persist_body_headers(store, message_id, parsed)?;
    }
    // 正文落库即戳醒 AI 流水线：用户亲手打开的邮件优先进入总结队列，
    // 不等下一轮兜底轮询（worker 内部按开关/scope 自行短路）。
    crate::ai::triage::TRIAGE_WAKE.notify_one();
    // 正文到手：Jev 由信封级升级为正文级二次评分。
    crate::ai::jev::JEV_WAKE.notify_one();

    let (text, html, attachments, html_synthesized) = render_message(raw, parsed.as_ref());
    let to_cc = parsed.as_ref().map_or_else(String::new, to_cc_addresses);
    refresh_search_index_from_body(store, message_id, &to_cc, &text, &attachments);
    ensure_body_request(epoch, pending)?;
    Ok(MessageBodyDto {
        message_id: message_id.to_string(),
        text,
        html,
        html_synthesized,
        downloaded: true,
        charset_repair_failure: None,
        attachments,
        reply_headers: parsed.as_ref().and_then(reply_headers),
    })
}

struct DownloadedBody {
    raw: Vec<u8>,
    imap_mapping: Option<ImapMessageUid>,
}

#[cfg(test)]
#[path = "protocol_body_tests.rs"]
mod protocol_body_tests;

async fn download_body(
    message_id: Uuid,
    account: &Account,
    store: &Arc<Mutex<MailboxStore>>,
    database: &DbService,
    resolve_credentials: fn(Uuid, &Account) -> Result<ResolvedImapCredentials, String>,
) -> Result<DownloadedBody, String> {
    let account_id = account.id;
    if account.protocol == ProtocolKind::Jmap {
        let mapping = store
            .lock()
            .map_err(|error| error.to_string())?
            .jmap_mapping_by_message_id(message_id)
            .map_err(|error| error.to_string())?
            .filter(|mapping| mapping.account_id == account_id)
            .ok_or("JMAP 邮件标识不可用，请重新同步账户")?;
        let (client, token) =
            super::jmap_sync::connect_with_credentials(database, account, resolve_credentials)
                .await?;
        crate::require_app_unlocked()?;
        return client
            .download_email_mime(
                &mailbox_backends::jmap::JmapAuth {
                    access_token: &token,
                },
                &mapping.email_id,
            )
            .await
            .map(|raw| DownloadedBody {
                raw,
                imap_mapping: None,
            })
            .map_err(|error| error.to_string());
    }
    let server_config = {
        let guard = store.lock().map_err(|error| error.to_string())?;
        load_or_infer_server_config(&guard, account)?
    };
    let username = login_username(account, &server_config);
    let credentials = resolve_credentials(account_id, account)?;
    if account.protocol == ProtocolKind::Pop3Smtp {
        let config = Pop3ConnectionConfig {
            account_id,
            host: server_config.incoming.host,
            port: server_config.incoming.port,
            security: server_config.incoming.security,
            timeout: NETWORK_TIMEOUT,
        };
        let proxy = {
            let guard = store.lock().map_err(|error| error.to_string())?;
            load_imap_proxy_target(&guard, account_id)?
        };
        let client = match proxy {
            Some(target) => Pop3Client::with_proxy(config, target),
            None => Pop3Client::new(config),
        };
        let backend = Pop3Backend::new(
            client,
            Pop3BackendAuth {
                username,
                secret: credentials.secret,
            },
        );
        crate::require_app_unlocked()?;
        return fetch_pop3_body(&backend, message_id).await;
    }
    let client = {
        let guard = store.lock().map_err(|error| error.to_string())?;
        build_imap_client(account_id, &server_config, &guard)?
    };
    let backend = ImapMailboxBackend::new(
        account_id,
        Arc::clone(store),
        Arc::new(client),
        ImapBackendAuth {
            username,
            secret: credentials.secret,
            secret_kind: credentials.secret_kind,
        },
    );
    crate::require_app_unlocked()?;
    backend
        .fetch_message_body_with_mapping(message_id)
        .await
        .map(|(raw, mapping)| DownloadedBody {
            raw,
            imap_mapping: Some(mapping),
        })
        .map_err(|error| error.to_string())
}

async fn fetch_pop3_body(
    backend: &Pop3Backend,
    message_id: Uuid,
) -> Result<DownloadedBody, String> {
    let raw = tokio::time::timeout(NETWORK_TIMEOUT, backend.fetch_message_body(message_id))
        .await
        .map_err(|_| "POP3_BODY_TIMEOUT: 正文下载超时".to_owned())?
        .map_err(|error| error.to_string())?;
    Ok(DownloadedBody {
        raw,
        imap_mapping: None,
    })
}

pub(super) async fn complete_body_state(
    db: &DbService,
    message_id: Uuid,
) -> Result<CompleteBodyState, String> {
    db.read(move |store| store.complete_body_state(message_id))
        .await
        .map_err(|error| error.to_string())
}

pub(super) fn ensure_body_request(
    epoch: u64,
    pending: Option<&mut BodyRequest>,
) -> Result<(), String> {
    if let Some(request) = pending {
        request.check()?;
    }
    body_cache::ensure_current(epoch)
}

fn is_ews_body_reference(reference: &str) -> bool {
    reference.starts_with(crate::ews_sync::EWS_BODY_REF_PREFIX)
}

fn ews_read_item_id(state: &CompleteBodyState) -> Option<&str> {
    state.ews_item_id.as_deref().or_else(|| {
        // 兼容旧库和本地复制的待读引用。写回操作仍只使用独立 ItemId。
        state
            .reference
            .as_deref()
            .and_then(crate::ews_sync::ews_item_id_from_body_ref)
    })
}

fn needs_ews_mime(current: &CompleteBodyState, body: &MessageBodyDto) -> bool {
    current.ews_item_id.is_some()
        && !current
            .reference
            .as_deref()
            .is_some_and(BlobStore::is_repaired_ews_mime)
        && body.attachments.is_empty()
        && (current.has_attachment || has_cid_reference(body.html.as_deref()))
}

fn refresh_search_index_from_body(
    store: &Mutex<MailboxStore>,
    message_id: Uuid,
    to_cc: &str,
    body_text: &str,
    attachments: &[MailAttachmentDto],
) {
    let Ok(guard) = store.lock() else {
        return;
    };
    let Ok(envelope) = guard.message_envelope(message_id) else {
        return;
    };
    let attachment_names =
        mailbox_storage::join_search_values(attachments.iter().map(|att| att.filename.as_str()));
    let _ = guard.upsert_search_document_full(
        envelope.account_id,
        message_id,
        to_cc,
        body_text,
        &attachment_names,
    );
}

/// 保存完整原文和缓存账目，释放写入所需的临时数据后再解析 MIME。
fn persist_full_body(
    blobs: &BlobStore,
    store: &Arc<Mutex<MailboxStore>>,
    message_id: Uuid,
    raw: &[u8],
    imap_mapping: Option<&ImapMessageUid>,
) -> Result<(), String> {
    if let Some(mapping) = imap_mapping {
        return persist_imap_full_body(blobs, store, mapping, raw);
    }
    let _inflight = blobs.acquire_inflight_guard(&format!("messages/{message_id}/body.emlpart"));
    let body_ref = blobs
        .put_message_body(message_id, raw)
        .map_err(|error| error.to_string())?;
    let guard = store.lock().map_err(|error| error.to_string())?;
    guard
        .set_message_body_ref_partial(message_id, &body_ref, false)
        .map_err(|error| error.to_string())?;
    guard
        .touch_body_cache(
            message_id,
            &body_ref,
            u64::try_from(raw.len()).unwrap_or(u64::MAX),
            chrono::Utc::now().timestamp(),
        )
        .map_err(|error| error.to_string())?;
    crate::maintenance::wake_maintenance();
    Ok(())
}

pub(super) fn persist_imap_full_body(
    blobs: &BlobStore,
    store: &Mutex<MailboxStore>,
    mapping: &ImapMessageUid,
    raw: &[u8],
) -> Result<(), String> {
    let (body_ref, inflight) = blobs
        .put_prefetched_message_body(mapping.message_id, raw)
        .map_err(|error| error.to_string())?;
    let publication = store
        .lock()
        .map_err(|error| error.to_string())
        .and_then(|store| {
            store
                .publish_imap_full_message_body(
                    mapping,
                    &body_ref,
                    u64::try_from(raw.len()).unwrap_or(u64::MAX),
                    chrono::Utc::now().timestamp(),
                )
                .map_err(|error| error.to_string())
        });
    drop(inflight);
    if !matches!(&publication, Ok(true))
        && let Ok(store) = store.lock()
        && let Ok(orphaned) = store.filter_orphaned_blob_refs(std::slice::from_ref(&body_ref))
    {
        let _ = blobs.delete_refs(&orphaned);
    }
    crate::maintenance::wake_maintenance();
    if !publication? {
        return Err("IMAP_BODY_MAPPING_CHANGED_REQUIRES_RESYNC: 邮件位置或文件夹版本已更新，请先重新同步文件夹。".to_owned());
    }
    Ok(())
}

/// 信封日期来自 `INTERNALDATE` 或入库时间兜底时，改用 MIME 发信时间。
fn persist_body_headers(
    store: &Mutex<MailboxStore>,
    message_id: Uuid,
    parsed: &mail_parser::Message<'_>,
) -> Result<(), String> {
    let guard = store.lock().map_err(|error| error.to_string())?;
    if let Some(epoch) = parsed.date().map(mail_parser::DateTime::to_timestamp)
        && guard
            .message_envelope(message_id)
            .map_err(|error| error.to_string())?
            .date_epoch
            != Some(epoch)
    {
        guard
            .update_message_date_epoch(message_id, epoch)
            .map_err(|error| error.to_string())?;
    }
    let (rfc_mid, in_reply_to, references) = threading_headers(parsed);
    if rfc_mid.is_some() || in_reply_to.is_some() || references.is_some() {
        let _ = guard.update_message_threading_headers(
            message_id,
            rfc_mid.as_deref(),
            in_reply_to.as_deref(),
            references.as_deref(),
        );
    }
    Ok(())
}

pub(super) async fn try_cached_body(
    db: &DbService,
    blobs: &BlobStore,
    message_id: Uuid,
    epoch: u64,
    pending: Option<&mut BodyRequest>,
) -> Result<Option<MessageBodyDto>, String> {
    let current = complete_body_state(db, message_id).await?;
    read_cached_body(db, blobs, message_id, &current, epoch, pending).await
}

pub(super) async fn read_cached_body(
    db: &DbService,
    blobs: &BlobStore,
    message_id: Uuid,
    current: &CompleteBodyState,
    epoch: u64,
    mut pending: Option<&mut BodyRequest>,
) -> Result<Option<MessageBodyDto>, String> {
    let Some(body_ref) = current
        .reference
        .as_deref()
        .filter(|reference| !is_ews_body_reference(reference))
    else {
        return Ok(None);
    };
    if let Some(request) = pending.as_deref_mut() {
        request.check()?;
    }
    body_cache::ensure_epoch(epoch)?;
    let _reading = blobs
        .acquire_inflight_guard(body_ref)
        .map_err(|error| error.to_string())?;
    // 维护可能在读引用后已逐出；此时按缓存未命中重新下载。
    let Some(body) = body_cache::read_cached_render(blobs, message_id, body_ref, epoch)? else {
        return Ok(None);
    };
    ensure_body_request(epoch, pending.as_deref_mut())?;
    let now = chrono::Utc::now().timestamp();
    if current.needs_access_record(body.raw_bytes, now) {
        let mut recent = body.last_access_record.lock().await;
        let now = chrono::Utc::now().timestamp();
        if recent.is_none_or(|recorded| !CompleteBodyState::access_is_recent(recorded, now)) {
            let reference = body_ref.to_owned();
            let bytes = body.raw_bytes;
            db.write(move |store| {
                store.note_cached_body_access(message_id, &reference, bytes, now)
            })
            .await
            .map_err(|error| error.to_string())?;
            *recent = Some(now);
        }
        ensure_body_request(epoch, pending.as_deref_mut())?;
    }
    let output = body.body.clone();
    if current.ews_preview_needs_repair
        && !output.text.trim().is_empty()
        && !output.text.contains('\u{fffd}')
    {
        let state = current.clone();
        let text = output.text.clone();
        let recipients = mailbox_storage::join_search_values(
            output
                .reply_headers
                .iter()
                .flat_map(|header| header.to.iter().chain(&header.cc))
                .map(|address| {
                    address.display_name.as_ref().map_or_else(
                        || address.address.clone(),
                        |name| format!("{name} {}", address.address),
                    )
                }),
        );
        let attachments = mailbox_storage::join_search_values(
            output
                .attachments
                .iter()
                .map(|attachment| attachment.filename.as_str()),
        );
        // 缓存仍可阅读。写入失败可在下一次打开时重试。
        let _ = db
            .write(move |store| {
                store.repair_ews_cached_search_document(
                    &state,
                    message_id,
                    &recipients,
                    &text,
                    &attachments,
                )
            })
            .await;
        ensure_body_request(epoch, pending.as_deref_mut())?;
    }
    if let Some(request) = pending {
        request.check()?;
    }
    body_cache::ensure_epoch(epoch)?;
    Ok(Some(output))
}

pub(super) fn cached_body_dto(message_id: Uuid, bytes: &[u8]) -> MessageBodyDto {
    let parsed = parse_rfc822(bytes);
    let (text, html, attachments, html_synthesized) = render_message(bytes, parsed.as_ref());
    MessageBodyDto {
        message_id: message_id.to_string(),
        text,
        html,
        html_synthesized,
        downloaded: false,
        charset_repair_failure: None,
        attachments,
        reply_headers: parsed.as_ref().and_then(reply_headers),
    }
}

/// Exchange/EWS：按 `ItemId` 调 `GetItem`，落 blob 后返回正文。
async fn load_ews_body(
    message_id: Uuid,
    item_id: &str,
    state: &CompleteBodyState,
    repairing: bool,
    store: &Arc<Mutex<MailboxStore>>,
    blobs: &BlobStore,
) -> Result<MessageBodyDto, String> {
    crate::require_app_unlocked()?;
    if item_id.is_empty() {
        return Err("EWS ItemId 为空，请重新同步该账户。".to_owned());
    }
    let (account, endpoint, username) = {
        let guard = store.lock().map_err(|error| error.to_string())?;
        let account = load_account(&guard, state.account_id)?;
        if account.protocol != ProtocolKind::Exchange {
            return Err("非 Exchange 账户不应走 EWS 正文路径。".to_owned());
        }
        let (endpoint, username) =
            crate::ews_sync::resolve_ews_endpoint_and_user_pub(&guard, &account)?;
        (account, endpoint, username)
    };
    let auth = crate::ews_sync::ews_auth_for_account(&account, username)?;
    let client = mailbox_backends::EwsClient::with_config(
        mailbox_backends::EwsConnectionConfig::new(endpoint),
    )
    .map_err(|error| error.to_string())?;
    let try_mime = state.has_attachment || repairing;
    if try_mime {
        if let Some(body) =
            fetch_ews_mime(message_id, item_id, state, store, blobs, &client, &auth).await?
        {
            return Ok(body);
        }
        if repairing {
            return Err("EWS_MIME_ATTACHMENT_MISSING".to_owned());
        }
    }
    crate::require_app_unlocked()?;
    let ews_body = client
        .get_item_body(&auth, item_id)
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    // Exchange 的附件标志可能不包含仅有 CID 内嵌图片的邮件。
    if !try_mime
        && has_cid_reference(ews_body.html.as_deref())
        && let Some(body) =
            fetch_ews_mime(message_id, item_id, state, store, blobs, &client, &auth).await?
    {
        return Ok(body);
    }

    // 保存含地址头的 MIME，让缓存读取和全文索引共用解析结果。
    let mut address_headers = String::new();
    for (name, addresses) in [
        ("To", &ews_body.to),
        ("Cc", &ews_body.cc),
        ("Reply-To", &ews_body.reply_to),
    ] {
        if !addresses.is_empty() {
            let joined = addresses
                .iter()
                .map(ews_mailbox_header)
                .collect::<Vec<_>>()
                .join(", ");
            let _ = write!(address_headers, "{name}: {joined}\r\n");
        }
    }
    let raw_bytes = if let Some(html) = ews_body.html.as_ref().filter(|h| !h.trim().is_empty()) {
        format!("{address_headers}Content-Type: text/html; charset=utf-8\r\n\r\n{html}")
            .into_bytes()
    } else {
        format!(
            "{address_headers}Content-Type: text/plain; charset=utf-8\r\n\r\n{}",
            ews_body.text
        )
        .into_bytes()
    };

    publish_ews_body(message_id, item_id, state, store, blobs, &raw_bytes, false)?;

    let parsed = parse_rfc822(&raw_bytes);
    let (text, html, attachments, html_synthesized) = render_message(&raw_bytes, parsed.as_ref());
    let final_text = if text.trim().is_empty() && !ews_body.text.is_empty() {
        ews_body.text
    } else if text.trim().is_empty() {
        ews_body.raw
    } else {
        text
    };
    let to_cc = parsed.as_ref().map_or_else(String::new, to_cc_addresses);
    refresh_search_index_from_body(store, message_id, &to_cc, &final_text, &attachments);
    crate::maintenance::wake_maintenance();
    Ok(MessageBodyDto {
        message_id: message_id.to_string(),
        text: final_text,
        html: html.or(ews_body.html),
        html_synthesized,
        downloaded: true,
        charset_repair_failure: None,
        attachments,
        reply_headers: (!ews_body.to.is_empty()
            || !ews_body.cc.is_empty()
            || !ews_body.reply_to.is_empty())
        .then_some(ReplyHeadersDto {
            to: ews_body.to,
            cc: ews_body.cc,
            reply_to: ews_body.reply_to,
        }),
    })
}

async fn fetch_ews_mime(
    message_id: Uuid,
    item_id: &str,
    state: &CompleteBodyState,
    store: &Mutex<MailboxStore>,
    blobs: &BlobStore,
    client: &EwsClient,
    auth: &mailbox_backends::EwsAuth,
) -> Result<Option<MessageBodyDto>, String> {
    let Ok(raw) = client.get_item_mime(auth, item_id).await else {
        return Ok(None);
    };
    crate::require_app_unlocked()?;
    let Some(parsed) = parse_rfc822(&raw) else {
        return Ok(None);
    };
    let (text, html, attachments, html_synthesized) = render_message(&raw, Some(&parsed));
    if attachments.is_empty() {
        return Ok(None);
    }
    publish_ews_body(message_id, item_id, state, store, blobs, &raw, true)?;
    refresh_search_index_from_body(
        store,
        message_id,
        &to_cc_addresses(&parsed),
        &text,
        &attachments,
    );
    crate::maintenance::wake_maintenance();
    Ok(Some(MessageBodyDto {
        message_id: message_id.to_string(),
        text,
        html,
        html_synthesized,
        downloaded: true,
        charset_repair_failure: None,
        attachments,
        reply_headers: reply_headers(&parsed),
    }))
}

const EWS_BODY_MAPPING_CHANGED: &str = "EWS_BODY_MAPPING_CHANGED";

fn publish_ews_body(
    message_id: Uuid,
    item_id: &str,
    state: &CompleteBodyState,
    store: &Mutex<MailboxStore>,
    blobs: &BlobStore,
    raw: &[u8],
    has_attachments: bool,
) -> Result<(), String> {
    crate::require_app_unlocked()?;
    let (reference, inflight) = blobs
        .put_prefetched_message_body(message_id, raw)
        .map_err(|error| error.to_string())?;
    let published = store
        .lock()
        .map_err(|error| error.to_string())?
        .publish_ews_body(
            message_id,
            item_id,
            state.reference.as_deref(),
            &reference,
            has_attachments,
        )
        .map_err(|error| error.to_string());
    drop(inflight);
    if !matches!(published, Ok(true))
        && let Ok(store) = store.lock()
        && let Ok(orphaned) = store.filter_orphaned_blob_refs(std::slice::from_ref(&reference))
    {
        let _ = blobs.delete_refs(&orphaned);
    }
    published?
        .then_some(())
        .ok_or_else(|| EWS_BODY_MAPPING_CHANGED.to_owned())
}

fn ews_mailbox_header(mailbox: &EmailAddress) -> String {
    mailbox
        .display_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .map_or_else(
            || mailbox.address.clone(),
            |name| {
                let escaped = name
                    .replace(['\r', '\n'], " ")
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"");
                format!("\"{escaped}\" <{}>", mailbox.address)
            },
        )
}

pub(super) fn is_graph_server_config(config: Option<&AccountServerConfig>) -> bool {
    config.is_some_and(|cfg| {
        cfg.source.eq_ignore_ascii_case("graph")
            || cfg
                .incoming
                .host
                .to_ascii_lowercase()
                .contains("graph.microsoft.com")
    })
}

pub(super) fn protocol_not_implemented_error(protocol: &str) -> String {
    let message = if protocol == "Graph" {
        "此版本尚未接入 Microsoft Graph 邮件同步。Exchange 本地部署可继续使用组织提供的 EWS 端点。Exchange Online 的 Graph 迁移需要单独完成租户授权与邮箱功能验证。".to_owned()
    } else {
        format!("此版本尚未接入 {protocol} 邮件同步。")
    };
    let dto = crate::dtos::AppCommandErrorDto::from_app_error(AppError::validation(
        "PROTOCOL_NOT_IMPLEMENTED",
        message,
    ));
    serde_json::to_string(&dto).unwrap_or_else(|_| {
        format!("PROTOCOL_NOT_IMPLEMENTED: {protocol} mail sync is not implemented")
    })
}

pub(super) async fn sync_tempmail_branch(
    app: Option<&AppHost>,
    account_id: Uuid,
) -> Result<AccountSyncReportDto, String> {
    use super::sync_now::{emit_stage_event, simple_folder_report};
    emit_stage_event(
        app,
        account_id,
        "tempmail",
        Some("INBOX"),
        Some(1),
        Some(2),
        Some(0),
    );
    let (inbox_n, sent_n, sent_error) =
        crate::tempmail::sync_temp_email_account(account_id).await?;
    let total = inbox_n.saturating_add(sent_n);
    emit_stage_event(
        app,
        account_id,
        "done",
        Some("Sent"),
        Some(2),
        Some(2),
        Some(total),
    );
    Ok(AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced: 2,
        total_inserted: total,
        folders: vec![
            simple_folder_report(String::new(), "INBOX".to_owned(), inbox_n, 0, None),
            simple_folder_report(String::new(), "Sent".to_owned(), sent_n, 0, sent_error),
        ],
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn graph_server_config_returns_structured_protocol_not_implemented_error() {
        let ep = mailbox_core::MailServerPreset {
            host: "outlook.office365.com".to_owned(),
            port: 443,
            security: mailbox_core::SocketSecurity::Ssl,
        };
        let mut cfg = mailbox_core::AccountServerConfig {
            account_id: uuid::Uuid::new_v4(),
            source: "ews".to_owned(),
            domain: "outlook.com".to_owned(),
            incoming: ep.clone(),
            outgoing: ep,
            auth_hint: String::new(),
            incoming_username: None,
            outgoing_username: None,
        };
        assert!(!super::is_graph_server_config(Some(&cfg)));
        cfg.incoming.host = "https://graph.microsoft.com/v1.0".to_owned();
        assert!(super::is_graph_server_config(Some(&cfg)));
        assert!(
            super::protocol_not_implemented_error("Graph").contains("PROTOCOL_NOT_IMPLEMENTED")
        );
    }
}
