use super::*;

/// 把 outbox 操作解析为与网络无关的回放动作。
///
/// `SetFlags` 从 `add_keywords`/`remove_keywords` 推导 `$Seen`/`$Flagged`，其余 keyword
/// 进入自定义 keyword 列表。
///
/// # Errors
///
/// 当 payload JSON 非法或缺少必需字段时返回校验错误。
pub fn plan_outbox_action(operation: &OutboxOperation) -> AppResult<PlannedOutboxAction> {
    let payload: serde_json::Value = serde_json::from_str(&operation.payload_json)
        .map_err(|error| AppError::validation("OUTBOX_PAYLOAD_JSON_INVALID", error.to_string()))?;
    match operation.kind {
        OutboxOperationKind::Move => Ok(PlannedOutboxAction::Move {
            message_id: payload_uuid(&payload, "message_id")?,
            target_folder_id: payload_uuid(&payload, "target_folder_id")?,
        }),
        OutboxOperationKind::Copy => Ok(PlannedOutboxAction::Copy {
            source_message_id: payload_uuid(&payload, "source_message_id")?,
            target_folder_id: payload_uuid(&payload, "target_folder_id")?,
            new_message_id: payload_optional_uuid(&payload, "new_message_id")?,
        }),
        OutboxOperationKind::SetFlags => {
            let mut add = keyword_list(&payload, "add_keywords");
            add.extend(keyword_list(&payload, "add_labels"));
            let mut remove = keyword_list(&payload, "remove_keywords");
            remove.extend(keyword_list(&payload, "remove_labels"));
            // 兼容两种 payload 形状：UI/批量主路径写布尔 `seen`/`flagged`，
            // mark_junk 等写 `add_keywords`/`remove_keywords`。布尔字段优先。
            let seen = payload
                .get("seen")
                .and_then(serde_json::Value::as_bool)
                .or_else(|| derive_flag(&add, &remove, "$Seen"));
            let flagged = payload
                .get("flagged")
                .and_then(serde_json::Value::as_bool)
                .or_else(|| derive_flag(&add, &remove, "$Flagged"));
            let custom = add
                .into_iter()
                .filter(|kw| kw != "$Seen" && kw != "$Flagged")
                .collect();
            let remove_custom = remove
                .into_iter()
                .filter(|kw| kw != "$Seen" && kw != "$Flagged")
                .collect();
            Ok(PlannedOutboxAction::SetFlags {
                message_id: payload_uuid(&payload, "message_id")?,
                patch: FlagPatch {
                    seen,
                    flagged,
                    custom_keywords: custom,
                    remove_custom_keywords: remove_custom,
                },
            })
        }
        OutboxOperationKind::Delete => Ok(PlannedOutboxAction::Delete {
            message_id: payload_uuid(&payload, "message_id")?,
            mailbox_path: payload_optional_string(&payload, "mailbox_path"),
            uid: payload_optional_u32(&payload, "uid"),
            ews_item_id: payload_optional_string(&payload, "ews_item_id"),
        }),
        OutboxOperationKind::CreateFolder => Ok(PlannedOutboxAction::CreateFolder {
            path: payload_string(&payload, "path")?,
        }),
        OutboxOperationKind::DeleteFolder => Ok(PlannedOutboxAction::DeleteFolder {
            path: payload_string(&payload, "path")?,
        }),
        OutboxOperationKind::RenameFolder => Ok(PlannedOutboxAction::RenameFolder {
            from: payload_string(&payload, "from")?,
            to: payload_string(&payload, "to")?,
        }),
        OutboxOperationKind::MoveFolder => {
            let to_parent_kind = payload
                .get("to_parent_kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("root")
                .to_owned();
            let to_parent_remote_id = payload
                .get("to_parent_remote_id")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            Ok(PlannedOutboxAction::MoveFolder {
                remote_folder_id: payload_string(&payload, "remote_folder_id")?,
                to_parent_kind,
                to_parent_remote_id,
            })
        }
        OutboxOperationKind::AppendDraft => Ok(PlannedOutboxAction::AppendDraft {
            message_id: payload_uuid(&payload, "message_id")?,
            folder_id: payload_uuid(&payload, "folder_id")?,
        }),
        OutboxOperationKind::Send => Ok(PlannedOutboxAction::Send),
        OutboxOperationKind::SetFolderSubscription => {
            Ok(PlannedOutboxAction::SetFolderSubscription {
                path: payload_string(&payload, "path")?,
                subscribed: payload
                    .get("subscribed")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or_else(|| {
                        AppError::validation("OUTBOX_PAYLOAD_MISSING", "missing field subscribed")
                    })?,
            })
        }
    }
}
