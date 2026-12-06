mod compose;
mod read;
mod write;

use super::{ApiError, Reply, transport::Api};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Serialize)]
pub(super) struct Method {
    #[serde(rename = "method")]
    pub name: &'static str,
    description: &'static str,
    params: &'static str,
    example: &'static str,
    pub write: bool,
    confirmation: bool,
}

macro_rules! methods {
    ($(($name:literal, $description:literal, $params:literal, $example:literal, $write:literal, $confirm:literal)),+ $(,)?) => {
        const METHODS: &[Method] = &[$(Method {name:$name, description:$description, params:$params, example:$example, write:$write, confirmation:$confirm}),+];
    };
}

methods![
    (
        "methods",
        "List supported operations",
        "{}",
        "{}",
        false,
        false
    ),
    (
        "accounts.list",
        "List linked accounts",
        "{}",
        "{}",
        false,
        false
    ),
    (
        "folders.list",
        "List folders and unread counts",
        "accountId?: UUID, locale?: zh-CN|en-US",
        "{}",
        false,
        false
    ),
    (
        "messages.list",
        "List messages in one folder or the unified inbox",
        "folderId?: UUID, unified?: boolean, unreadOnly?: boolean, limit?: 1..200, offset?: integer",
        "{\"unified\":true,\"unreadOnly\":true}",
        false,
        false
    ),
    (
        "messages.search",
        "Search using Mailbox query syntax",
        "query: string, accountId?: UUID, folderId?: UUID, limit?: 1..200, offset?: integer",
        "{\"query\":\"from:alice@example.test\"}",
        false,
        false
    ),
    (
        "messages.thread",
        "List a mail conversation",
        "threadId: UUID, limit?: 1..200, offset?: integer",
        "{\"threadId\":\"UUID\"}",
        false,
        false
    ),
    (
        "messages.get",
        "Read headers, body and attachment metadata",
        "messageId: UUID, format?: text|html|both, maxChars?: integer",
        "{\"messageId\":\"UUID\",\"format\":\"text\"}",
        false,
        false
    ),
    (
        "attachments.save",
        "Save one attachment to a new absolute path",
        "messageId: UUID, attachmentId: integer, path: absolute path",
        "{\"messageId\":\"UUID\",\"attachmentId\":0,\"path\":\"C:/files/report.pdf\"}",
        true,
        false
    ),
    (
        "messages.mark",
        "Set read or starred flags",
        "messageIds: UUID[], seen?: boolean, flagged?: boolean",
        "{\"messageIds\":[\"UUID\"],\"seen\":true}",
        true,
        false
    ),
    (
        "messages.move",
        "Move messages to a folder",
        "messageIds: UUID[], targetFolderId: UUID",
        "{\"messageIds\":[\"UUID\"],\"targetFolderId\":\"UUID\"}",
        true,
        false
    ),
    (
        "messages.archive",
        "Move messages to each account's Archive folder",
        "messageIds: UUID[]",
        "{\"messageIds\":[\"UUID\"]}",
        true,
        false
    ),
    (
        "messages.label",
        "Add or remove labels",
        "messageIds: UUID[], add?: string[], remove?: string[]",
        "{\"messageIds\":[\"UUID\"],\"add\":[\"follow-up\"]}",
        true,
        false
    ),
    (
        "drafts.list",
        "List draft envelopes",
        "accountId?: UUID, limit?: 1..200, offset?: integer",
        "{}",
        false,
        false
    ),
    (
        "drafts.save",
        "Create or update a draft",
        "draftId?: UUID, accountId: UUID, identityId?: UUID, to?: address[], cc?: address[], bcc?: address[], subject?: string, textBody?: string, replyToMessageId?: UUID, forwardMessageId?: UUID",
        "{\"accountId\":\"UUID\",\"to\":[\"alice@example.test\"],\"subject\":\"Hello\",\"textBody\":\"Hi Alice!\"}",
        true,
        false
    ),
    (
        "sync.now",
        "Queue immediate mail sync",
        "accountId?: UUID",
        "{}",
        true,
        false
    ),
    (
        "messages.send",
        "Ask Mailbox user to send a frozen message",
        "draftId: UUID or drafts.save fields, timeoutSec?: 1..900, requestId?: string",
        "{\"draftId\":\"UUID\",\"requestId\":\"send-report-2026-12\"}",
        true,
        true
    ),
    (
        "messages.delete",
        "Ask Mailbox user to move messages to Trash",
        "messageIds: UUID[], timeoutSec?: 1..900, requestId?: string",
        "{\"messageIds\":[\"UUID\"]}",
        true,
        true
    ),
];

pub(super) fn find(name: &str) -> Option<&'static Method> {
    METHODS.iter().find(|method| method.name == name)
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, ApiError> {
    serde_json::from_value(params).map_err(|_| ApiError::invalid())
}

fn service(error: impl std::fmt::Display) -> ApiError {
    ApiError::service(&error.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountFilter {
    account_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Page {
    limit: u32,
    offset: u32,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            limit: 50,
            offset: 0,
        }
    }
}

impl Page {
    fn validated(&self) -> Result<(u32, u32), ApiError> {
        if (1..=200).contains(&self.limit) {
            Ok((self.limit, self.offset))
        } else {
            Err(ApiError::invalid())
        }
    }
}

pub(super) async fn dispatch(api: &Arc<Api>, method: &Method, params: Value) -> Reply {
    if !params.is_object() {
        return Err(ApiError::invalid());
    }
    if method.name != "methods" && api.paths != crate::platform::app_paths().map_err(service)? {
        return Err(ApiError::unavailable());
    }
    match method.name {
        "methods" => Ok(json!(METHODS)),
        "accounts.list" => read::accounts().await,
        "folders.list" => read::folders(parse(params)?).await,
        "messages.list" => read::list(parse(params)?).await,
        "messages.search" => read::search(parse(params)?).await,
        "messages.thread" => read::thread(parse(params)?).await,
        "messages.get" => read::get(parse(params)?).await,
        "attachments.save" => write::attachment(parse(params)?).await,
        "messages.mark" => write::mark(parse(params)?).await,
        "messages.move" => write::move_to(parse(params)?).await,
        "messages.archive" => write::archive(parse(params)?).await,
        "messages.label" => write::label(parse(params)?).await,
        "messages.delete" => write::delete(api, params).await,
        "drafts.list" => read::drafts(parse(params)?).await,
        "drafts.save" => compose::save(parse(params)?).await,
        "messages.send" => compose::send(api, params).await,
        "sync.now" => write::sync(parse(params)?).await,
        _ => unreachable!("method table and dispatch are defined together"),
    }
}
