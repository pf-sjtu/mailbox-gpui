use super::*;

pub(crate) fn execute_message_batch(
    store: &MailboxStore,
    config: &AppConfig,
    request: MessageBatchRequestDto,
) -> Result<MessageBatchResultDto, String> {
    let MessageBatchRequestDto {
        message_ids,
        action,
        batch_limit,
    } = request;
    let requested_count =
        u32::try_from(message_ids.len()).map_err(|_| "too many message ids".to_owned())?;
    let batch_limit = batch_limit.unwrap_or(1000).clamp(1, 1000);
    let parsed_ids = message_ids
        .iter()
        .map(|id| Uuid::parse_str(id).map_err(|error| format!("{id}: {error}")))
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = MessageBatchResultDto {
        requested_count,
        attempted_count: 0,
        success_count: 0,
        failure_count: 0,
        queued_sync_operation_ids: Vec::new(),
        queued_moves: std::collections::HashMap::new(),
        failures: Vec::new(),
    };

    // 账户/文件夹解析缓存：批量内同账户项共享一次查询结果。
    let mut resolve = BatchResolveCache::default();
    for chunk in parsed_ids.chunks(usize::try_from(batch_limit).unwrap_or(1000)) {
        // 标已读/未读走批式路径：一次账户映射 + 单事务更新 + 单事务 outbox 入队。
        if matches!(
            action,
            MessageBatchActionDto::MarkRead | MessageBatchActionDto::MarkUnread
        ) {
            apply_seen_batch(
                store,
                config,
                &mut resolve,
                chunk,
                matches!(action, MessageBatchActionDto::MarkRead),
                &mut result,
            );
            continue;
        }
        for message_id in chunk {
            result.attempted_count += 1;
            match execute_message_batch_item(store, config, &mut resolve, *message_id, &action) {
                Ok(operation_ids) => {
                    result.success_count += 1;
                    if matches!(action, MessageBatchActionDto::Move { .. })
                        && let Some(operation_id) = operation_ids.first()
                    {
                        result
                            .queued_moves
                            .insert(message_id.to_string(), *operation_id);
                    }
                    result
                        .queued_sync_operation_ids
                        .extend(operation_ids.into_iter().map(|id| id.to_string()));
                }
                Err(error) => {
                    result.failure_count += 1;
                    result.failures.push(MessageBatchFailureDto {
                        message_id: message_id.to_string(),
                        error,
                    });
                }
            }
        }
    }
    if !result.queued_sync_operation_ids.is_empty() {
        crate::outbox_worker::wake_outbox_worker();
    }
    Ok(result)
}

/// 批量操作内的解析缓存：账户按主键、文件夹列表按账户缓存。
#[derive(Default)]
pub(crate) struct BatchResolveCache {
    pub(crate) accounts: std::collections::HashMap<Uuid, Account>,
    pub(crate) folders: std::collections::HashMap<Uuid, Vec<Folder>>,
}

impl BatchResolveCache {
    pub(crate) fn account(
        &mut self,
        store: &MailboxStore,
        account_id: Uuid,
    ) -> Result<Account, String> {
        if let Some(account) = self.accounts.get(&account_id) {
            return Ok(account.clone());
        }
        let account = store
            .account_by_id(account_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("account not found: {account_id}"))?;
        self.accounts.insert(account_id, account.clone());
        Ok(account)
    }

    pub(crate) fn folders(
        &mut self,
        store: &MailboxStore,
        account_id: Uuid,
    ) -> Result<Vec<Folder>, String> {
        if let Some(folders) = self.folders.get(&account_id) {
            return Ok(folders.clone());
        }
        let folders = store
            .list_folders(account_id)
            .map_err(|error| error.to_string())?;
        self.folders.insert(account_id, folders.clone());
        Ok(folders)
    }
}

/// 批量标已读/未读：本地 seen 更新与 outbox 入队同一事务；缺失/失败按项计入 `result`。
pub(crate) fn apply_seen_batch(
    store: &MailboxStore,
    config: &AppConfig,
    resolve: &mut BatchResolveCache,
    chunk: &[Uuid],
    seen: bool,
    result: &mut MessageBatchResultDto,
) {
    result.attempted_count += u32::try_from(chunk.len()).unwrap_or(u32::MAX);
    // 已逐条计入失败的 id，整批失败时不得重复计数。
    let mut recorded_failures = std::collections::HashSet::new();
    let fail_all = |result: &mut MessageBatchResultDto,
                    recorded: &std::collections::HashSet<Uuid>,
                    chunk: &[Uuid],
                    error: String| {
        for message_id in chunk {
            if recorded.contains(message_id) {
                continue;
            }
            result.failure_count += 1;
            result.failures.push(MessageBatchFailureDto {
                message_id: message_id.to_string(),
                error: error.clone(),
            });
        }
    };
    let account_ids = match store
        .message_account_ids(chunk)
        .map_err(|error| error.to_string())
    {
        Ok(map) => map,
        Err(error) => return fail_all(result, &recorded_failures, chunk, error),
    };
    // 预先解析每条消息的服务端写入资格；无映射/账户解析失败按项失败，不进事务。
    let mut updates: Vec<(Uuid, Option<OutboxOperation>)> = Vec::with_capacity(chunk.len());
    for message_id in chunk {
        let Some(account_id) = account_ids.get(message_id) else {
            recorded_failures.insert(*message_id);
            result.failure_count += 1;
            result.failures.push(MessageBatchFailureDto {
                message_id: message_id.to_string(),
                error: format!("message not found: {message_id}"),
            });
            continue;
        };
        match resolve.account(store, *account_id).and_then(|account| {
            should_enqueue_existing_message_server_ops(store, &account, config, *message_id)
        }) {
            Ok(true) => {
                let payload_json =
                    match serde_json::to_string(&json!({"message_id": message_id, "seen": seen})) {
                        Ok(payload) => payload,
                        Err(error) => {
                            return fail_all(result, &recorded_failures, chunk, error.to_string());
                        }
                    };
                updates.push((
                    *message_id,
                    Some(OutboxOperation {
                        id: Uuid::new_v4(),
                        account_id: *account_id,
                        kind: OutboxOperationKind::SetFlags,
                        payload_json,
                        status: OutboxOperationStatus::Pending,
                        retry_count: 0,
                        last_error_json: None,
                    }),
                ));
            }
            Ok(false) => updates.push((*message_id, None)),
            Err(error) => {
                recorded_failures.insert(*message_id);
                result.failure_count += 1;
                result.failures.push(MessageBatchFailureDto {
                    message_id: message_id.to_string(),
                    error,
                });
            }
        }
    }
    let applied_ids = match store.set_messages_seen_with_outbox(&updates, seen) {
        Ok(ids) => ids.into_iter().collect::<std::collections::HashSet<_>>(),
        Err(error) => return fail_all(result, &recorded_failures, chunk, error.to_string()),
    };
    for (message_id, operation) in &updates {
        if !applied_ids.contains(message_id) {
            result.failure_count += 1;
            result.failures.push(MessageBatchFailureDto {
                message_id: message_id.to_string(),
                error: format!("message not found: {message_id}"),
            });
            continue;
        }
        result.success_count += 1;
        if let Some(operation) = operation {
            result
                .queued_sync_operation_ids
                .push(operation.id.to_string());
        }
    }
}

pub(crate) fn execute_message_batch_item(
    store: &MailboxStore,
    config: &AppConfig,
    resolve: &mut BatchResolveCache,
    message_id: Uuid,
    action: &MessageBatchActionDto,
) -> Result<Vec<Uuid>, String> {
    let message = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?;
    let account = resolve.account(store, message.account_id)?;
    // 本地缓存操作：已读/未读始终允许改本地库。
    // 删除、移动、垃圾箱和标签等操作要求服务端写权限。
    account_allows_server_write_operations(&account, config)?;
    let enqueue_server =
        should_enqueue_existing_message_server_ops(store, &account, config, message_id)?;

    match action {
        // 标已读/未读由 execute_message_batch 的批式路径处理，不进逐项执行。
        MessageBatchActionDto::MarkRead | MessageBatchActionDto::MarkUnread => {
            Err("seen actions are handled by apply_seen_batch".to_owned())
        }
        MessageBatchActionDto::Delete | MessageBatchActionDto::DeletePermanently => {
            // 已在 Trash 内的邮件再删除即永久删除；不能入队源与目标相同的 MOVE。
            let trash_folder = if matches!(action, MessageBatchActionDto::Delete) {
                resolve
                    .folders(store, message.account_id)?
                    .into_iter()
                    .find(|folder| {
                        folder.special_use == Some(SpecialUse::Trash)
                            && folder.id != message.folder_id
                    })
            } else {
                None
            };
            if let Some(trash_folder) = trash_folder {
                // 本地移动到 Trash 与 outbox 意图同事务；失败整体回滚。
                let operation = if enqueue_server {
                    Some(build_message_operation(
                        message.account_id,
                        OutboxOperationKind::Move,
                        &json!({
                            "message_id": message_id,
                            "target_folder_id": trash_folder.id,
                            "move_source_folder_id": message.folder_id,
                        }),
                    )?)
                } else {
                    None
                };
                let operation_id = operation.as_ref().map(|operation| operation.id);
                let operations: &[OutboxOperation] = operation.as_slice();
                store
                    .move_message_to_folder_with_outbox(message_id, trash_folder.id, operations)
                    .map_err(|error| error.to_string())?;
                return Ok(operation_id.into_iter().collect());
            }
            // 远端删除意图与本地删除同一事务提交，不留孤儿操作。
            let operations: Vec<OutboxOperation> = if enqueue_server {
                remote_delete_payload(store, message_id)
                    .map(|payload| {
                        build_message_operation(
                            message.account_id,
                            OutboxOperationKind::Delete,
                            &payload,
                        )
                    })
                    .transpose()?
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };
            let queued: Vec<Uuid> = operations.iter().map(|operation| operation.id).collect();
            let orphans = store
                .delete_message_with_outbox(message_id, &operations)
                .map_err(|error| error.to_string())?;
            if !orphans.is_empty()
                && let Ok(paths) = AppPaths::default_paths()
                && let Ok(blobs) = BlobStore::open_app_blobs(&paths)
            {
                let _ = blobs.delete_refs(&orphans);
            }
            Ok(queued)
        }
        MessageBatchActionDto::Move { target_folder_id } => {
            let target_folder_id =
                Uuid::parse_str(target_folder_id).map_err(|error| error.to_string())?;
            // 同夹移动为空操作：不写库、不入队，避免远端同夹 MOVE 清掉 UID 映射。
            if message.folder_id == target_folder_id {
                return Ok(Vec::new());
            }
            let operation = if enqueue_server {
                Some(build_message_operation(
                    message.account_id,
                    OutboxOperationKind::Move,
                    &json!({
                        "message_id": message_id,
                        "target_folder_id": target_folder_id,
                        "move_source_folder_id": message.folder_id,
                    }),
                )?)
            } else {
                None
            };
            let operation_id = operation.as_ref().map(|operation| operation.id);
            let operations: &[OutboxOperation] = operation.as_slice();
            store
                .move_message_to_folder_with_outbox(message_id, target_folder_id, operations)
                .map_err(|error| error.to_string())?;
            Ok(operation_id.into_iter().collect())
        }
        MessageBatchActionDto::AddLabels { labels }
        | MessageBatchActionDto::RemoveLabels { labels } => {
            // 合并标签集合与 outbox 意图同事务；失败整体回滚。
            let mut merged = store
                .message_labels(message_id)
                .map_err(|error| error.to_string())?;
            let remove = matches!(action, MessageBatchActionDto::RemoveLabels { .. });
            if remove {
                merged.retain(|label| !labels.iter().any(|removed| removed.trim() == label));
            }
            for label in labels
                .iter()
                .map(|label| label.trim())
                .filter(|label| !remove && !label.is_empty())
            {
                if !merged.iter().any(|item| item == label) {
                    merged.push(label.to_owned());
                }
            }
            let operation = if enqueue_server && account.protocol == ProtocolKind::ImapSmtp {
                Some(build_message_operation(
                    message.account_id,
                    OutboxOperationKind::SetFlags,
                    &if remove {
                        json!({"message_id": message_id, "remove_labels": labels})
                    } else {
                        json!({"message_id": message_id, "add_labels": labels})
                    },
                )?)
            } else {
                None
            };
            let operation_id = operation.as_ref().map(|operation| operation.id);
            let operations: &[OutboxOperation] = operation.as_slice();
            store
                .update_message_state_with_outbox(
                    message_id,
                    None,
                    None,
                    None,
                    None,
                    Some(&merged),
                    operations,
                )
                .map_err(|error| error.to_string())?;
            Ok(operation_id.into_iter().collect())
        }
        MessageBatchActionDto::MarkJunk => {
            mark_message_junk(store, resolve, &message, account.protocol, enqueue_server)
        }
    }
}
