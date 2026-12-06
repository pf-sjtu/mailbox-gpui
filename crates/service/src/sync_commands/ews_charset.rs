//! 阅读器打开历史 Exchange 缓存时的单封编码修复。

use super::{
    CharsetRepairFailure as Failure, MessageBodyDto,
    body::{
        BodyReadContext, cached_body_dto, complete_body_state, ensure_body_request,
        read_cached_body,
    },
    body_cache,
    body_requests::{BodyRequest, foreground_for_body},
    parse::{parse_rfc822, render_message, reply_headers, to_cc_addresses},
};
use mailbox_backends::{EwsClient, EwsConnectionConfig};
use mailbox_core::{Account, AccountStatus, AppConfig, AppPaths, ProtocolKind};
use mailbox_storage::{BlobStore, CompleteBodyState, MailboxStore, join_search_values};
use std::{collections::VecDeque, sync::Mutex, time::Instant};
use uuid::Uuid;

const ATTEMPT_LIMIT: usize = 256;
const REPLACEMENT: char = '\u{fffd}';
static ATTEMPTS: Mutex<VecDeque<Attempt>> = Mutex::new(VecDeque::new());

struct Attempt {
    message_id: Uuid,
    count: u32,
    next: Instant,
}

pub(super) type RepairStarted = Box<dyn FnOnce(Option<MessageBodyDto>) + Send>;

pub(super) async fn repair_if_needed(
    context: &BodyReadContext<'_>,
    initial: &CompleteBodyState,
    cached: Option<&MessageBodyDto>,
    mut pending: Option<&mut BodyRequest>,
    started: RepairStarted,
) -> Result<Option<MessageBodyDto>, String> {
    if !needs_refetch(context.blobs, initial, cached) {
        return Ok(None);
    }
    if crate::network_policy::require_network_access().is_err() {
        return Ok(Some(fallback(context, initial, cached, Failure::Offline)));
    }
    let _permit = foreground_for_body(initial.account_id, pending.as_deref_mut()).await?;
    ensure_body_request(context.epoch, pending.as_deref_mut())?;
    let state = complete_body_state(context.db, context.message_id).await?;
    let refreshed;
    let cached = if state.reference == initial.reference {
        cached
    } else {
        refreshed = read_cached_body(
            context.db,
            context.blobs,
            context.message_id,
            &state,
            context.epoch,
            pending.as_deref_mut(),
        )
        .await?;
        refreshed.as_ref()
    };
    if !needs_refetch(context.blobs, &state, cached) {
        return Ok(cached.cloned());
    }
    let Some(item_id) = state.ews_item_id.as_deref() else {
        return Ok(None);
    };
    let Ok(store) = MailboxStore::open_app_database(context.paths) else {
        return Ok(Some(fallback(context, &state, cached, Failure::Failed)));
    };
    let (client, account, username) =
        match repair_connection(context.paths, &store, state.account_id) {
            Ok(connection) => connection,
            Err(reason) => return Ok(Some(fallback(context, &state, cached, reason))),
        };
    ensure_body_request(context.epoch, pending.as_deref_mut())?;
    if !begin_attempt(context.message_id) {
        return Ok(Some(fallback(context, &state, cached, Failure::RetryLater)));
    }
    let auth = match crate::ews_sync::ews_auth_for_account(&account, username) {
        Ok(auth) => auth,
        Err(error) => {
            finish_attempt(context.message_id, Some(&error));
            return Ok(Some(fallback(
                context,
                &state,
                cached,
                Failure::AccountUnavailable,
            )));
        }
    };
    ensure_body_request(context.epoch, pending.as_deref_mut())?;
    started(cached.cloned());
    let fetch = async {
        client
            .get_item_mime(&auth, item_id)
            .await
            .map_err(|error| error.to_string())
    };
    let fetched = if let Some(request) = pending.as_deref_mut() {
        request.run_until_cancelled(fetch).await
    } else {
        fetch.await
    };
    if let Err(error) = ensure_body_request(context.epoch, pending) {
        finish_attempt(context.message_id, Some(&error));
        return Err(error);
    }
    let result = fetched.and_then(|raw| publish(context, &state, &store, &raw));
    finish_attempt(
        context.message_id,
        result.as_ref().err().map(String::as_str),
    );
    body_cache::ensure_current(context.epoch)?;
    match result {
        Ok(body) => Ok(Some(body)),
        Err(_) => Ok(Some(fallback(context, &state, cached, Failure::Failed))),
    }
}

fn needs_refetch(
    blobs: &BlobStore,
    state: &CompleteBodyState,
    cached: Option<&MessageBodyDto>,
) -> bool {
    state.ews_item_id.is_some()
        && cached.map_or(state.ews_damaged_preview.is_some(), |body| {
            has_replacements(&body.text, body.html.as_deref())
                && state.reference.as_deref().is_none_or(|reference| {
                    blobs.read(reference).map_or(true, |raw| {
                        is_legacy_transcode(&raw) || parse_rfc822(&raw).is_none()
                    })
                })
        })
}

fn has_replacements(text: &str, html: Option<&str>) -> bool {
    text.contains(REPLACEMENT) || html.is_some_and(|html| html.contains(REPLACEMENT))
}

fn is_legacy_transcode(raw: &[u8]) -> bool {
    // 旧 EWS Body 回退只合成这些地址头和最后一个固定 UTF-8 Content-Type。
    let Some((headers, _)) = std::str::from_utf8(raw)
        .ok()
        .and_then(|s| s.split_once("\r\n\r\n"))
    else {
        return false;
    };
    let mut lines = headers.rsplit("\r\n");
    matches!(
        lines.next(),
        Some("Content-Type: text/plain; charset=utf-8" | "Content-Type: text/html; charset=utf-8")
    ) && lines.all(|line| {
        ["To: ", "Cc: ", "Reply-To: "]
            .iter()
            .any(|prefix| line.starts_with(prefix))
    })
}

fn fallback(
    context: &BodyReadContext<'_>,
    state: &CompleteBodyState,
    cached: Option<&MessageBodyDto>,
    reason: Failure,
) -> MessageBodyDto {
    let mut body = cached.cloned().unwrap_or_else(|| {
        let mut body = cached_body_dto(context.message_id, &[]);
        if let Some(snippet) = state.ews_damaged_preview.as_deref() {
            body.text = mailbox_core::preview::strip_image_placeholders(snippet).into_owned();
        }
        body
    });
    body.charset_repair_failure = Some(reason);
    body
}

fn repair_connection(
    paths: &AppPaths,
    store: &MailboxStore,
    account_id: Uuid,
) -> Result<(EwsClient, Account, String), Failure> {
    let account = store
        .account_by_id(account_id)
        .map_err(|_| Failure::Failed)?
        .filter(|account| account.protocol == ProtocolKind::Exchange)
        .ok_or(Failure::AccountUnavailable)?;
    let config = AppConfig::load_from_paths(paths).map_err(|_| Failure::Failed)?;
    if crate::message::account_policy_for(&account, &config).is_some_and(|policy| policy.read_only)
    {
        return Err(Failure::ReadOnly);
    }
    if account.status != AccountStatus::Active {
        return Err(Failure::AccountUnavailable);
    }
    let (endpoint, username) = crate::ews_sync::resolve_ews_endpoint_and_user_pub(store, &account)
        .map_err(|_| Failure::AccountUnavailable)?;
    if system_is_offline(&endpoint) {
        return Err(Failure::Offline);
    }
    let client =
        EwsClient::with_config(EwsConnectionConfig::new(endpoint)).map_err(|_| Failure::Failed)?;
    Ok((client, account, username))
}

#[cfg(windows)]
fn system_is_offline(endpoint: &str) -> bool {
    use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
    // 环回端点不依赖外网。其余端点允许只有局域网访问的 Exchange 配置。
    if url::Url::parse(endpoint).is_ok_and(|url| match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain("localhost")) => true,
        _ => false,
    }) {
        return false;
    }
    NetworkInformation::GetConnectionProfiles().is_ok_and(|profiles| {
        profiles.into_iter().all(|profile| {
            matches!(
                profile.GetNetworkConnectivityLevel(),
                Ok(NetworkConnectivityLevel::None)
            )
        })
    })
}

#[cfg(not(windows))]
fn system_is_offline(_endpoint: &str) -> bool {
    false
}

fn publish(
    context: &BodyReadContext<'_>,
    state: &CompleteBodyState,
    store: &MailboxStore,
    raw: &[u8],
) -> Result<MessageBodyDto, String> {
    let parsed = parse_rfc822(raw).ok_or("EWS_CHARSET_MIME_INVALID")?;
    let (text, html, attachments, html_synthesized) = render_message(raw, Some(&parsed));
    if text.trim().is_empty() || has_replacements(&text, html.as_deref()) {
        return Err("EWS_CHARSET_MIME_UNUSABLE".to_owned());
    }
    let recipients = to_cc_addresses(&parsed);
    let names = join_search_values(
        attachments
            .iter()
            .map(|attachment| attachment.filename.as_str()),
    );
    body_cache::ensure_current(context.epoch)?;
    let (reference, guard) = context
        .blobs
        .put_repaired_ews_mime(context.message_id, raw)
        .map_err(|error| error.to_string())?;
    let published = body_cache::ensure_current(context.epoch).and_then(|()| {
        store
            .publish_ews_charset_repair(
                state,
                context.message_id,
                &reference,
                !attachments.is_empty(),
                (&recipients, &text, &names),
            )
            .map_err(|error| error.to_string())
    });
    drop(guard);
    if !matches!(published, Ok(true))
        && let Ok(orphaned) = store.filter_orphaned_blob_refs(std::slice::from_ref(&reference))
    {
        let _ = context.blobs.delete_refs(&orphaned);
    }
    if !published? {
        return Err("EWS_BODY_MAPPING_CHANGED".to_owned());
    }
    crate::maintenance::wake_maintenance();
    Ok(MessageBodyDto {
        message_id: context.message_id.to_string(),
        text,
        html,
        html_synthesized,
        downloaded: true,
        attachments,
        reply_headers: reply_headers(&parsed),
        charset_repair_failure: None,
    })
}

fn begin_attempt(message_id: Uuid) -> bool {
    let Ok(mut attempts) = ATTEMPTS.lock() else {
        return false;
    };
    let now = Instant::now();
    let previous = attempts
        .iter()
        .position(|entry| entry.message_id == message_id);
    if previous.is_some_and(|index| now < attempts[index].next) {
        return false;
    }
    let count = previous
        .and_then(|index| attempts.remove(index))
        .map_or(1, |entry| entry.count.saturating_add(1));
    if attempts.len() == ATTEMPT_LIMIT {
        if let Some(expired) = attempts.iter().position(|entry| now >= entry.next) {
            attempts.remove(expired);
        } else {
            return false;
        }
    }
    attempts.push_back(Attempt {
        message_id,
        count,
        next: now + crate::runtime::failure_backoff(false, "inbox", count),
    });
    true
}

fn finish_attempt(message_id: Uuid, error: Option<&str>) {
    if let Ok(mut attempts) = ATTEMPTS.lock()
        && let Some(index) = attempts
            .iter()
            .position(|entry| entry.message_id == message_id)
    {
        if let Some(error) = error {
            let entry = &mut attempts[index];
            let auth = crate::runtime::authentication_rejected(error);
            entry.next =
                Instant::now() + crate::runtime::failure_backoff(auth, "inbox", entry.count);
        } else {
            attempts.remove(index);
        }
    }
}
