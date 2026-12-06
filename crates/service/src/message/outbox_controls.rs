use super::*;

/// 加载正在搜索的同步条目已缓存的收件人索引。
///
/// # Errors
/// 应用锁定或数据库服务不可用时返回错误。
pub async fn outbox_indexed_recipients(
    account_id: Uuid,
    ids: Vec<Uuid>,
) -> AppResult<std::collections::HashMap<Uuid, String>> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    crate::database::service()?
        .read(move |store| {
            Ok(ids
                .into_iter()
                .filter_map(|id| {
                    store
                        .outbox_indexed_recipients(account_id, id)
                        .ok()
                        .flatten()
                        .map(|text| (id, text))
                })
                .collect())
        })
        .await
}
pub use mailbox_storage::OutboxControl;

/// 读取活动发件箱队列。
///
/// # Errors
/// 应用锁定或队列读取失败时返回错误。
pub async fn active_outbox_list(
    account_id: Uuid,
) -> AppResult<Vec<mailbox_storage::ComposeOutboxEntry>> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    crate::database::service()?
        .read(move |store| store.active_compose_outbox_entries(account_id))
        .await
}

/// 发件箱中的本地撰写内容。
pub struct OutboxDraftPreview {
    /// 发送快照的主题。
    pub subject: String,
    /// 收件人、抄送及密送。
    pub recipients: String,
    /// 有界纯文本正文。
    pub body: String,
}

#[derive(serde::Deserialize)]
struct PreviewSnapshot {
    subject: String,
    text_body: String,
    #[serde(default)]
    to: Vec<mailbox_core::EmailAddress>,
    #[serde(default)]
    cc: Vec<mailbox_core::EmailAddress>,
    #[serde(default)]
    bcc: Vec<mailbox_core::EmailAddress>,
}

/// 从活动发件条目的快照读取本地预览。
///
/// # Errors
/// 应用锁定、文件不可用或快照损坏时返回错误。
pub async fn outbox_draft_previews(
    account_id: Uuid,
) -> AppResult<std::collections::HashMap<String, OutboxDraftPreview>> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    let paths = AppPaths::default_paths()?;
    crate::database::service()?
        .read(move |store| {
            let blobs = BlobStore::open_app_blobs(&paths)?;
            Ok(store
                .active_compose_outbox_entries(account_id)?
                .into_iter()
                .filter_map(|entry| {
                    if entry.kind == "writeback" {
                        return None;
                    }
                    let reference = entry.preview_snapshot_ref.or_else(|| {
                        let id = entry.local_message_id.as_deref()?.parse().ok()?;
                        store.message_body_ref(id).ok().flatten()
                    })?;
                    let bytes = blobs.read(&reference).ok()?;
                    let snapshot: PreviewSnapshot = serde_json::from_slice(&bytes).ok()?;
                    let recipients = snapshot
                        .to
                        .into_iter()
                        .chain(snapshot.cc)
                        .chain(snapshot.bcc)
                        .map(|address| {
                            address.display_name.map_or_else(
                                || address.address.clone(),
                                |name| format!("{name} <{}>", address.address),
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    Some((
                        entry.id,
                        OutboxDraftPreview {
                            subject: snapshot.subject,
                            recipients,
                            body: snapshot.text_body.chars().take(1500).collect(),
                        },
                    ))
                })
                .collect())
        })
        .await
}

/// 处理一条指定账户的本地同步队列操作。
///
/// # Errors
/// 应用锁定、条目状态冲突或存储写入失败时返回错误。
pub async fn control_sync_outbox(
    account_id: Uuid,
    id: Uuid,
    control: OutboxControl,
) -> AppResult<()> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    crate::database::service()?
        .write(move |store| store.control_outbox_operation(account_id, id, control))
        .await?;
    if control != OutboxControl::Discard {
        crate::outbox_worker::wake_outbox_worker();
    }
    Ok(())
}
