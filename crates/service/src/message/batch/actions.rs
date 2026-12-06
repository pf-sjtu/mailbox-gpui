use super::*;

pub(crate) fn remove_message_labels(
    store: &MailboxStore,
    message_id: Uuid,
    labels: &[String],
) -> Result<(), mailbox_core::AppError> {
    let existing = store.message_labels(message_id)?;
    let remaining: Vec<String> = existing
        .into_iter()
        .filter(|item| !labels.iter().any(|label| label.trim() == item))
        .collect();
    store.replace_message_labels(message_id, &remaining)
}

pub(crate) fn mark_message_junk(
    store: &MailboxStore,
    resolve: &mut BatchResolveCache,
    message: &mailbox_core::MessageEnvelope,
    protocol: ProtocolKind,
    enqueue_server: bool,
) -> Result<Vec<Uuid>, String> {
    let junk_folder = resolve
        .folders(store, message.account_id)?
        .into_iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Junk))
        .ok_or_else(|| format!("junk folder not found for account {}", message.account_id))?;
    // 合并现有标签 + junk；移动、标签与 outbox 意图（keyword + move）同一事务提交。
    let mut labels = store
        .message_labels(message.id)
        .map_err(|error| error.to_string())?;
    if !labels.iter().any(|item| item == "junk") {
        labels.push("junk".to_owned());
    }
    let mut operations = Vec::new();
    if enqueue_server {
        // IMAP：先 STORE `$Junk`（UID 映射仍在源夹），再 MOVE；MOVE 成功后会删映射。
        if protocol == ProtocolKind::ImapSmtp {
            operations.push(build_message_operation(
                message.account_id,
                OutboxOperationKind::SetFlags,
                &json!({
                    "message_id": message.id,
                    "add_labels": ["junk"],
                    "add_keywords": ["$Junk"],
                    "remove_keywords": ["$NotJunk"],
                    "reason": "mark_junk"
                }),
            )?);
        }
        operations.push(build_message_operation(
            message.account_id,
            OutboxOperationKind::Move,
            &json!({"message_id": message.id, "target_folder_id": junk_folder.id, "reason": "mark_junk"}),
        )?);
    }
    let queued = operations.iter().map(|operation| operation.id).collect();
    store
        .update_message_state_with_outbox(
            message.id,
            Some(junk_folder.id),
            None,
            None,
            None,
            Some(&labels),
            &operations,
        )
        .map_err(|error| error.to_string())?;
    Ok(queued)
}
