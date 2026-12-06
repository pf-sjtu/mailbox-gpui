use super::{AccountFilter, Api, ApiError, Reply, parse, read, service};
use crate::{
    dtos::{MessageBatchActionDto, MessageUpdateFlagsRequestDto},
    message::{
        BatchResolveCache, account_for_message, execute_message_batch_item, message_update_flags,
        update_flags_and_enqueue,
    },
    sync_commands::{AccountSyncRequestDto, attachment},
};
use mailbox_core::{AppConfig, SpecialUse};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, sync::Arc};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Attachment {
    message_id: Uuid,
    #[serde(rename = "attachmentId")]
    index: usize,
    path: PathBuf,
}

pub(super) async fn attachment(params: Attachment) -> Reply {
    let path = params.path;
    if !safe_destination(&path) {
        return Err(ApiError::invalid());
    }
    let message_id = params.message_id.to_string();
    let body =
        crate::sync_commands::message_get_body(crate::sync_commands::MessageBodyRequestDto {
            message_id: message_id.clone(),
            request_id: None,
        })
        .await
        .map_err(service)?;
    let part = body
        .attachments
        .iter()
        .find(|part| part.attachment_index == params.index)
        .ok_or_else(|| {
            ApiError::new(
                "ATTACHMENT_NOT_FOUND",
                "The specified attachment was not found.",
            )
        })?;
    attachment::save_exact(
        message_id,
        part.filename.clone(),
        part.attachment_index,
        path.clone(),
    )
    .await
    .map_err(service)?;
    Ok(json!({"path":path,"filename":part.filename,"size":part.size}))
}

fn safe_destination(path: &std::path::Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && path.file_name().is_some()
        && path.components().all(|component| match component {
            Component::Prefix(prefix) => matches!(prefix.kind(), Prefix::Disk(_)),
            Component::Normal(part) => !part.to_string_lossy().contains(':'),
            Component::RootDir => true,
            _ => false,
        })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Batch {
    message_ids: Vec<Uuid>,
}

impl Batch {
    fn ids(self) -> Result<Vec<Uuid>, ApiError> {
        if !(1..=200).contains(&self.message_ids.len()) {
            return Err(ApiError::invalid());
        }
        let mut seen = HashSet::new();
        Ok(self
            .message_ids
            .into_iter()
            .filter(|id| seen.insert(*id))
            .collect())
    }
}

fn item<T: serde::Serialize>(id: Uuid, outcome: Result<T, ApiError>) -> Value {
    match outcome {
        Ok(data) => json!({"id":id,"ok":true,"data":data}),
        Err(error) => json!({"id":id,"ok":false,"error":error}),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Mark {
    #[serde(flatten)]
    batch: Batch,
    seen: Option<bool>,
    flagged: Option<bool>,
}

pub(super) async fn mark(params: Mark) -> Reply {
    if params.seen.is_none() && params.flagged.is_none() {
        return Err(ApiError::invalid());
    }
    let mut items = Vec::new();
    for id in params.batch.ids()? {
        crate::require_app_unlocked().map_err(service)?;
        let result = message_update_flags(MessageUpdateFlagsRequestDto {
            message_id: id.to_string(),
            seen: params.seen,
            flagged: params.flagged,
            pinned: None,
            labels: None,
        })
        .await
        .map(|result| json!({"operationId":result.queued_sync_operation_id}))
        .map_err(service);
        items.push(item(id, result));
    }
    Ok(json!(items))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Move {
    #[serde(flatten)]
    batch: Batch,
    target_folder_id: Uuid,
}

pub(super) async fn move_to(params: Move) -> Reply {
    let target = params.target_folder_id;
    let ids = params.batch.ids()?;
    let config = AppConfig::load_default().map_err(service)?;
    crate::database::service()
        .map_err(service)?
        .write(move |store| {
            let folder = store.folder_by_id(target)?;
            // 垃圾箱与垃圾邮件夹可能被服务端自动清理，等同删除，必须走确认流程。
            if matches!(
                folder.special_use,
                Some(SpecialUse::Trash | SpecialUse::Junk)
            ) {
                return Ok(Err(ApiError::new(
                    "CONFIRMATION_REQUIRED",
                    "Moving mail to Trash or Junk is not allowed directly; use messages.delete with Mailbox approval.",
                )));
            }
            let mut items = Vec::new();
            for id in ids {
                if crate::require_app_unlocked().is_err() {
                    return Ok(Err(ApiError::locked()));
                }
                let outcome = store
                    .message_envelope(id)
                    .map_err(service)
                    .and_then(|message| {
                        if message.account_id != folder.account_id {
                            return Err(ApiError::new(
                                "ACCOUNT_SCOPE_MISMATCH",
                                "The destination belongs to another account.",
                            ));
                        }
                        crate::execute_message_move(store, &config, id, target)
                            .map_err(service)
                            .map(|result| json!({"operationId": result.queued_sync_operation_id}))
                    });
                items.push(item(id, outcome));
            }
            Ok(Ok(json!(items)))
        })
        .await
        .map_err(service)?
}

pub(super) async fn archive(params: Batch) -> Reply {
    move_to_special(params.ids()?, SpecialUse::Archive).await
}

async fn move_to_special(ids: Vec<Uuid>, kind: SpecialUse) -> Reply {
    let config = AppConfig::load_default().map_err(service)?;
    crate::database::service()
        .map_err(service)?
        .write(move |store| {
            let mut cache = BatchResolveCache::default();
            let mut items = Vec::new();
            for id in ids {
                if crate::require_app_unlocked().is_err() {
                    return Ok(Err(ApiError::locked()));
                }
                let result = store
                    .message_envelope(id)
                    .and_then(|message| store.list_folders(message.account_id))
                    .map_err(service)
                    .and_then(|folders| {
                        let folder = folders
                            .into_iter()
                            .find(|folder| folder.special_use == Some(kind))
                            .ok_or_else(|| {
                                ApiError::new(
                                    "DESTINATION_UNAVAILABLE",
                                    "The account lacks the target folder.",
                                )
                            })?;
                        execute_message_batch_item(
                            store,
                            &config,
                            &mut cache,
                            id,
                            &MessageBatchActionDto::Move {
                                target_folder_id: folder.id.to_string(),
                            },
                        )
                        .map_err(service)
                        .map(|ids| json!({"operationIds":ids}))
                    });
                items.push(item(id, result));
            }
            crate::outbox_worker::wake_outbox_worker();
            Ok(Ok(json!(items)))
        })
        .await
        .map_err(service)?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Label {
    #[serde(flatten)]
    batch: Batch,
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
}

pub(super) async fn label(params: Label) -> Reply {
    if (params.add.is_empty() && params.remove.is_empty())
        || params
            .add
            .iter()
            .chain(&params.remove)
            .any(|label| label.trim().is_empty())
    {
        return Err(ApiError::invalid());
    }
    let ids = params.batch.ids()?;
    let config = AppConfig::load_default().map_err(service)?;
    crate::database::service()
        .map_err(service)?
        .write(move |store| {
            let mut items = Vec::new();
            for id in ids {
                if crate::require_app_unlocked().is_err() {
                    return Ok(Err(ApiError::locked()));
                }
                let result = account_for_message(store, id)
                    .and_then(|account| {
                        crate::account_allows_server_write_operations(&account, &config)
                    })
                    .map_err(service)
                    .and_then(|()| {
                        let mut labels = store.message_labels(id).map_err(service)?;
                        for label in &params.add {
                            if !labels.contains(label) {
                                labels.push(label.clone());
                            }
                        }
                        labels.retain(|label| !params.remove.contains(label));
                        update_flags_and_enqueue(
                            store,
                            &config,
                            id,
                            None,
                            None,
                            None,
                            Some(&labels),
                        )
                        .map(|result| json!({"operationId":result.queued_sync_operation_id}))
                        .map_err(service)
                    });
                items.push(item(id, result));
            }
            Ok(Ok(json!(items)))
        })
        .await
        .map_err(service)?
}

pub(super) async fn delete(api: &Arc<Api>, params: Value) -> Reply {
    let batch: Batch = parse(params.clone())?;
    let ids = batch.ids()?;
    super::super::confirm::request(api, "messages.delete", &params, async move {
        let count = ids.len();
        let preview_ids = ids.clone();
        let preview = read::db(move |store| {
            preview_ids
                .into_iter()
                .take(6)
                .map(|id| {
                    store
                        .message_envelope(id)
                        .map(|message| (message.subject, message.from.address))
                })
                .collect()
        })
        .await?;
        Ok((
            super::super::ConfirmationSummary::Delete { count, preview },
            move |_, id| async move {
                let items = move_to_special(ids, SpecialUse::Trash).await?;
                Ok(json!({"status":"queued","confirmationId":id,"items":items}))
            },
        ))
    })
    .await
}

pub(super) async fn sync(params: AccountFilter) -> Reply {
    let mut items = Vec::new();
    for account_id in read::account_ids(params.account_id).await? {
        let result = crate::runtime::runtime_sync_submit(AccountSyncRequestDto {
            account_id: account_id.clone(),
            lookback_days: Some(30),
            history_backfill: false,
            folder_id: None,
            folder_ids: None,
        })
        .map_or_else(
            |error| json!({"accountId":account_id,"ok":false,"error":service(error)}),
            |run| json!({"accountId":account_id,"ok":true,"runId":run.run_id}),
        );
        items.push(result);
    }
    Ok(json!({"status":"queued","items":items}))
}
