use super::{ApiError, Page, Reply, service};
use crate::{
    account::account_list,
    dtos::{
        FolderListRequestDto, MessageEnvelopeDto, MessageListThreadRequestDto, SearchFiltersDto,
        SearchQueryRequestDto,
    },
    folder::{folder_list, folder_unread_counts},
    message::{message_list_thread, search_query},
    sync_commands::{MessageBodyRequestDto, message_get_body},
};
use mailbox_core::{AppResult, SpecialUse};
use mailbox_storage::MailboxStore;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) async fn db<T: Send + 'static>(
    read: impl FnOnce(&MailboxStore) -> AppResult<T> + Send + 'static,
) -> Result<T, ApiError> {
    crate::database::service()
        .map_err(service)?
        .read(read)
        .await
        .map_err(service)
}

pub(super) async fn accounts() -> Reply {
    Ok(json!(account_list().await.map_err(service)?.into_iter().map(|account| json!({
        "id": account.account_id, "address": account.email, "displayName": account.display_name,
        "protocol": account.protocol, "status": account.status, "readOnly": account.policy_read_only,
        "receiveOnly": account.receive_only,
    })).collect::<Vec<_>>()))
}

pub(super) async fn account_ids(account_id: Option<Uuid>) -> Result<Vec<String>, ApiError> {
    if let Some(id) = account_id {
        return Ok(vec![id.to_string()]);
    }
    Ok(account_list()
        .await
        .map_err(service)?
        .into_iter()
        .map(|account| account.account_id)
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Folders {
    account_id: Option<Uuid>,
    locale: Option<String>,
}

pub(super) async fn folders(params: Folders) -> Reply {
    let mut entries = Vec::new();
    let chinese = match params.locale.as_deref() {
        None | Some("zh-CN") => true,
        Some("en-US") => false,
        _ => return Err(ApiError::invalid()),
    };
    for account_id in account_ids(params.account_id).await? {
        let request = || FolderListRequestDto {
            account_id: account_id.clone(),
        };
        let folders = folder_list(request()).await.map_err(service)?;
        let names = crate::folder::presentation::display(&folders, chinese);
        let unread: std::collections::HashMap<_, _> = folder_unread_counts(request())
            .await
            .map_err(service)?
            .into_iter()
            .map(|folder| (folder.folder_id, folder.unread))
            .collect();
        entries.extend(folders.into_iter().map(|folder| {
            json!({
                "id": folder.folder_id, "accountId": account_id,
                "displayName": names.get(&folder.folder_id).map(crate::folder::presentation::FolderPresentation::label),
                "specialUse": folder.special_use, "unread": unread.get(&folder.folder_id).copied().unwrap_or(0),
            })
        }));
    }
    Ok(json!(entries))
}

pub(super) fn envelope(row: &MessageEnvelopeDto) -> Value {
    json!({
        "id": row.message_id, "accountId": row.account_id, "folderId": row.folder_id,
        "threadId": row.thread_id, "from": {"address":row.from_address,"displayName":row.from_display_name},
        "subject": row.subject, "snippet": row.snippet, "seen": row.seen,
        "flagged": row.flagged, "hasAttachment": row.has_attachment, "dateEpoch": row.date_epoch,
    })
}

fn envelopes(rows: Vec<mailbox_core::MessageEnvelope>) -> Value {
    json!(
        rows.into_iter()
            .map(MessageEnvelopeDto::from_envelope)
            .map(|row| envelope(&row))
            .collect::<Vec<_>>()
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct List {
    folder_id: Option<Uuid>,
    #[serde(default)]
    unified: bool,
    #[serde(default)]
    unread_only: bool,
    #[serde(flatten)]
    page: Page,
}

pub(super) async fn list(params: List) -> Reply {
    let (limit, offset) = params.page.validated()?;
    if params.folder_id.is_some() == params.unified {
        return Err(ApiError::invalid());
    }
    let now = crate::runtime::now();
    let rows = db(move |store| {
        if let Some(id) = params.folder_id {
            store.list_message_envelopes_by_folders_view(
                &[id],
                limit,
                offset,
                None,
                now,
                params.unread_only,
            )
        } else {
            store.list_unified_inbox_envelopes_view(limit, offset, None, now, params.unread_only)
        }
    })
    .await?;
    Ok(envelopes(rows))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Search {
    query: String,
    account_id: Option<Uuid>,
    folder_id: Option<Uuid>,
    #[serde(flatten)]
    page: Page,
}

pub(super) async fn search(params: Search) -> Reply {
    let (limit, offset) = params.page.validated()?;
    if params.query.trim().is_empty() {
        return Err(ApiError::invalid());
    }
    let hits = search_query(SearchQueryRequestDto {
        query: params.query,
        limit,
        offset,
        account_id: params.account_id.map(|id| id.to_string()),
        folder_id: params.folder_id.map(|id| id.to_string()),
        sort: None,
        created_after: None,
        created_before: None,
        cursor_mode: false,
        after: None,
        filters: SearchFiltersDto::default(),
    })
    .await
    .map_err(service)?;
    Ok(json!(
        hits.into_iter()
            .map(|row| envelope(&row.message))
            .collect::<Vec<_>>()
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Thread {
    thread_id: Uuid,
    #[serde(flatten)]
    page: Page,
}

pub(super) async fn thread(params: Thread) -> Reply {
    let (limit, offset) = params.page.validated()?;
    let rows = message_list_thread(MessageListThreadRequestDto {
        thread_id: params.thread_id.to_string(),
        limit,
        offset,
    })
    .await
    .map_err(service)?;
    Ok(json!(
        rows.into_iter()
            .map(|row| envelope(&row))
            .collect::<Vec<_>>()
    ))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum BodyFormat {
    #[default]
    Text,
    Html,
    Both,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Get {
    message_id: Uuid,
    #[serde(default)]
    format: BodyFormat,
    max_chars: Option<usize>,
}

pub(super) async fn get(params: Get) -> Reply {
    let id = params.message_id;
    let message = db(move |store| store.message_envelope(id)).await?;
    let body = message_get_body(MessageBodyRequestDto {
        message_id: id.to_string(),
        request_id: None,
    })
    .await
    .map_err(service)?;
    let max = params.max_chars.unwrap_or(50_000).min(1_000_000);
    let text = (!matches!(params.format, BodyFormat::Html)).then(|| limited(&body.text, max));
    let html = (!matches!(params.format, BodyFormat::Text))
        .then(|| body.html.as_deref().map(|s| limited(s, max)))
        .flatten();
    let mut result = envelope(&MessageEnvelopeDto::from_envelope(message));
    let truncated =
        text.as_ref().is_some_and(|part| part.1) || html.as_ref().is_some_and(|part| part.1);
    result["text"] = json!(text.map(|part| part.0));
    result["html"] = json!(html.map(|part| part.0));
    result["truncated"] = json!(truncated);
    if let Some(headers) = body.reply_headers {
        result["to"] = json!(addresses(headers.to));
        result["cc"] = json!(addresses(headers.cc));
        result["replyTo"] = json!(addresses(headers.reply_to));
    }
    result["attachments"] =
        json!(body.attachments.into_iter().map(|part| json!({
        "id": part.attachment_index, "filename": part.filename, "mimeType": part.mime_type,
        "size": part.size, "inline": part.is_inline,
    })).collect::<Vec<_>>());
    Ok(result)
}

fn addresses(values: Vec<mailbox_core::EmailAddress>) -> Vec<Value> {
    values
        .into_iter()
        .map(|address| {
            json!({
                "address": address.address, "displayName": address.display_name,
            })
        })
        .collect()
}

fn limited(text: &str, limit: usize) -> (&str, bool) {
    text.char_indices()
        .nth(limit)
        .map_or((text, false), |(end, _)| (&text[..end], true))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Drafts {
    account_id: Option<Uuid>,
    #[serde(flatten)]
    page: Page,
}

pub(super) async fn drafts(params: Drafts) -> Reply {
    let (limit, offset) = params.page.validated()?;
    let ids = account_ids(params.account_id).await?;
    let ids: Vec<Uuid> = ids
        .iter()
        .map(|id| id.parse())
        .collect::<Result<_, _>>()
        .map_err(service)?;
    let rows = db(move |store| {
        let mut folders = Vec::new();
        for account_id in ids {
            folders.extend(
                store
                    .list_folders(account_id)?
                    .into_iter()
                    .filter(|folder| folder.special_use == Some(SpecialUse::Drafts))
                    .map(|folder| folder.id),
            );
        }
        store.list_message_envelopes_by_folders(&folders, limit, offset)
    })
    .await?;
    Ok(envelopes(rows))
}
