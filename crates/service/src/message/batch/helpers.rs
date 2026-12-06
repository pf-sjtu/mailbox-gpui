use super::*;

/// 只构造 outbox 意图不插入：供「本地变更 + outbox」组合事务使用。
pub(crate) fn build_message_operation(
    account_id: Uuid,
    kind: OutboxOperationKind,
    payload: &serde_json::Value,
) -> Result<OutboxOperation, String> {
    Ok(OutboxOperation {
        id: Uuid::new_v4(),
        account_id,
        kind,
        payload_json: serde_json::to_string(&payload).map_err(|error| error.to_string())?,
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    })
}

pub(crate) fn enqueue_message_operation(
    store: &MailboxStore,
    account_id: Uuid,
    kind: OutboxOperationKind,
    payload: &serde_json::Value,
) -> Result<Uuid, String> {
    let operation = build_message_operation(account_id, kind, payload)?;
    let operation_id = operation.id;
    store
        .enqueue_outbox_operation(&operation)
        .map_err(|error| error.to_string())?;
    crate::outbox_worker::wake_outbox_worker();
    Ok(operation_id)
}

pub(crate) fn account_for_message(
    store: &MailboxStore,
    message_id: Uuid,
) -> Result<Account, String> {
    let account_id = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?
        .account_id;
    store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))
}

pub(crate) fn require_account_server_write(
    store: &MailboxStore,
    config: &AppConfig,
    account_id: Uuid,
) -> Result<Account, String> {
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    account_allows_server_write_operations(&account, config)?;
    Ok(account)
}

/// 在本地目录写入前核对账户策略和实际的服务端回放能力。
pub(crate) fn require_folder_server_operation(
    store: &MailboxStore,
    config: &AppConfig,
    account_id: Uuid,
    kind: OutboxOperationKind,
) -> Result<(), String> {
    let account = require_account_server_write(store, config, account_id)?;
    let supported = match kind {
        OutboxOperationKind::CreateFolder
        | OutboxOperationKind::DeleteFolder
        | OutboxOperationKind::RenameFolder
        | OutboxOperationKind::SetFolderSubscription => account.protocol == ProtocolKind::ImapSmtp,
        OutboxOperationKind::MoveFolder => account.protocol == ProtocolKind::Exchange,
        _ => false,
    };
    if supported {
        Ok(())
    } else {
        Err("此邮箱协议不支持该服务端文件夹操作".to_owned())
    }
}

/// 为已支持的文件夹服务端写操作入 outbox，并在队列入口再次校验。
pub(crate) fn enqueue_folder_server_operation(
    store: &MailboxStore,
    config: &AppConfig,
    account_id: Uuid,
    kind: OutboxOperationKind,
    payload: &serde_json::Value,
) -> Result<Uuid, String> {
    require_folder_server_operation(store, config, account_id, kind)?;
    enqueue_message_operation(store, account_id, kind, payload)
}

pub(crate) fn account_allows_server_write_operations(
    account: &Account,
    config: &AppConfig,
) -> Result<(), String> {
    let Some(policy) = account_policy_for(account, config) else {
        return Ok(());
    };
    if policy.read_only && !policy.allow_write_tests {
        return Err(format!(
            "account {} is read-only; server write operation is blocked by account_policies",
            account.email
        ));
    }
    Ok(())
}

/// IMAP 与 Exchange 才入队消息级服务端写回；POP3/临时邮箱/JMAP 仅本地。
pub(crate) fn protocol_enqueues_message_server_ops(protocol: ProtocolKind) -> bool {
    matches!(protocol, ProtocolKind::ImapSmtp | ProtocolKind::Exchange)
}

pub(crate) fn should_enqueue_message_server_ops(account: &Account, config: &AppConfig) -> bool {
    account_allows_server_write_operations(account, config).is_ok()
        && protocol_enqueues_message_server_ops(account.protocol)
}

/// 已脱离当前 UID 的 IMAP 归档只更新本地，不为旧坐标创建写回意图。
pub(crate) fn should_enqueue_existing_message_server_ops(
    store: &MailboxStore,
    account: &Account,
    config: &AppConfig,
    message_id: Uuid,
) -> Result<bool, String> {
    if !should_enqueue_message_server_ops(account, config) {
        return Ok(false);
    }
    if account.protocol != ProtocolKind::ImapSmtp {
        return Ok(true);
    }
    store
        .imap_local_archive(message_id)
        .map(|archive| archive.is_none())
        .map_err(|error| error.to_string())
}

/// IMAP 需已有 UID 映射、Exchange 需已有 ItemId；仅本地夹不入队。
pub(crate) fn should_enqueue_message_copy(
    store: &MailboxStore,
    account: &Account,
    config: &AppConfig,
    source_message_id: Uuid,
    target_folder_id: Uuid,
) -> bool {
    if !should_enqueue_message_server_ops(account, config) {
        return false;
    }
    let target_local_only = store
        .folder_local_meta(target_folder_id)
        .ok()
        .flatten()
        .is_some_and(|meta| meta.local_only);
    if target_local_only {
        return false;
    }
    match account.protocol {
        ProtocolKind::ImapSmtp => store
            .imap_uid_by_message_id(source_message_id)
            .ok()
            .flatten()
            .is_some(),
        ProtocolKind::Exchange => store
            .ews_item_id(source_message_id)
            .ok()
            .flatten()
            .is_some(),
        _ => false,
    }
}

/// 构造服务端永久删除 payload：IMAP 用 mailbox+UID，Exchange 用 `ItemId`。
pub(crate) fn remote_delete_payload(
    store: &MailboxStore,
    message_id: Uuid,
) -> Option<serde_json::Value> {
    if let Ok(Some(mapping)) = store.imap_uid_by_message_id(message_id)
        && let Ok(folder) = store.folder_by_id(mapping.folder_id)
        && mapping.uid > 0
        && !folder.path.is_empty()
    {
        return Some(json!({
            "message_id": message_id,
            "mailbox_path": folder.path,
            "uid": mapping.uid,
        }));
    }
    if let Ok(Some(item_id)) = store.ews_item_id(message_id) {
        return Some(json!({
            "message_id": message_id,
            "ews_item_id": item_id,
        }));
    }
    None
}

/// 有远端映射时入队 `Delete`；没有则返回 `None`（仅本地）。
pub(crate) fn enqueue_remote_delete_if_mapped(
    store: &MailboxStore,
    account: &Account,
    config: &AppConfig,
    message_id: Uuid,
) -> Result<Option<Uuid>, String> {
    if !should_enqueue_message_server_ops(account, config) {
        return Ok(None);
    }
    let Some(payload) = remote_delete_payload(store, message_id) else {
        return Ok(None);
    };
    enqueue_message_operation(store, account.id, OutboxOperationKind::Delete, &payload).map(Some)
}
