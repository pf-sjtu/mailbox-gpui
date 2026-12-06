//! 只在可确认的远端失败后还原本地移动。
use crate::*;

pub(super) fn rollback_failed_message_move(
    tx: &rusqlite::Transaction<'_>,
    id: mailbox_core::OutboxOperationId,
) -> AppResult<()> {
    // 后续移动的来源是前一次乐观目标。前一次明确失败时，让下一次失败归位到真实来源。
    tx.execute(
        "UPDATE outbox_operations AS next SET payload_json = json_set(next.payload_json,
             '$.move_source_folder_id', json_extract(failed.payload_json, '$.move_source_folder_id'))
         FROM outbox_operations failed
         WHERE failed.id = ?1 AND failed.op_kind = 'move' AND failed.status = 'running'
           AND json_type(failed.payload_json, '$.move_source_folder_id') = 'text'
           AND next.rowid = (
               SELECT candidate.rowid FROM outbox_operations candidate
               WHERE candidate.account_id = failed.account_id AND candidate.rowid > failed.rowid
                 AND candidate.op_kind = 'move' AND json_valid(candidate.payload_json)
                 AND json_extract(candidate.payload_json, '$.message_id') =
                     json_extract(failed.payload_json, '$.message_id')
               ORDER BY candidate.rowid LIMIT 1
           )
           AND next.status = 'pending' AND next.requires_remote_verification = 0
           AND json_extract(next.payload_json, '$.move_source_folder_id') =
               json_extract(failed.payload_json, '$.target_folder_id')",
        [id.to_string()],
    )
    .map_err(|error| storage_error(&error))?;
    tx.execute(
        "UPDATE messages AS message SET folder_id = json_extract(op.payload_json, '$.move_source_folder_id')
         FROM outbox_operations op
         WHERE op.id = ?1 AND op.op_kind = 'move' AND op.status = 'running'
           AND json_valid(op.payload_json) AND message.account_id = op.account_id
           AND message.id = json_extract(op.payload_json, '$.message_id')
           AND message.folder_id = json_extract(op.payload_json, '$.target_folder_id')
           AND EXISTS (SELECT 1 FROM folders source WHERE source.account_id = op.account_id
                       AND source.id = json_extract(op.payload_json, '$.move_source_folder_id'))
           AND NOT EXISTS (SELECT 1 FROM outbox_operations newer
             WHERE newer.account_id = op.account_id AND newer.rowid > op.rowid
               AND newer.op_kind = 'move'
               AND CASE WHEN json_valid(newer.payload_json) THEN json_extract(newer.payload_json, '$.message_id') END
                   = message.id)",
        [id.to_string()],
    ).map_err(|error| storage_error(&error))?;
    Ok(())
}

#[derive(serde::Deserialize)]
struct Payload {
    folder_id: String,
    reparent_rollback: Snapshot,
}

#[derive(serde::Deserialize)]
struct Snapshot {
    previous_parent: Option<String>,
    expected_parent: Option<String>,
    previous_path: String,
    expected_path: String,
    separator: Option<char>,
    previous_sort_order: Option<i64>,
}

pub(super) fn rollback_failed_reparent(
    tx: &rusqlite::Transaction<'_>,
    id: mailbox_core::OutboxOperationId,
) -> AppResult<()> {
    let pending: Option<(String, String)> = tx.query_row(
        "SELECT op.account_id, op.payload_json FROM outbox_operations op
         WHERE op.id = ?1 AND op.op_kind IN ('move_folder', 'rename_folder')
           AND op.status = 'running' AND json_valid(op.payload_json)
           AND json_type(op.payload_json, '$.reparent_rollback') = 'object'
           AND NOT EXISTS (SELECT 1 FROM outbox_operations newer
             WHERE newer.account_id=op.account_id AND newer.rowid>op.rowid
               AND newer.op_kind IN ('move_folder', 'rename_folder', 'delete_folder')
               AND CASE WHEN json_valid(newer.payload_json) THEN json_extract(newer.payload_json,'$.folder_id') END
                   = json_extract(op.payload_json, '$.folder_id'))",
        [id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional().map_err(|error| storage_error(&error))?;
    let Some((account, payload)) = pending else {
        return Ok(());
    };
    let Ok(Payload {
        folder_id,
        reparent_rollback: snapshot,
    }) = serde_json::from_str(&payload)
    else {
        return Ok(());
    };
    let moved = restore_folder(tx, &account, &folder_id, &snapshot)?;
    if moved {
        tx.execute(
            "UPDATE folder_local_meta SET sort_order = ?1 WHERE folder_id = ?2",
            (snapshot.previous_sort_order, folder_id),
        )
        .map_err(|error| storage_error(&error))?;
    }
    Ok(())
}

fn restore_folder(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    folder: &str,
    snapshot: &Snapshot,
) -> AppResult<bool> {
    let previous_prefix = snapshot
        .separator
        .map(|separator| format!("{}{separator}", snapshot.previous_path));
    let expected_prefix = snapshot
        .separator
        .map(|separator| format!("{}{separator}", snapshot.expected_path));
    // 避免覆盖同步已恢复的旧路径，或将目录放回一个已消失的父级。
    let changed = tx.execute(
        "UPDATE folders SET parent_id = :previous_parent, path = :previous_path
           WHERE id = :folder AND account_id = :account AND parent_id IS :expected_parent
             AND path = :expected_path
             AND (:previous_parent IS NULL OR EXISTS (SELECT 1 FROM folders parent
                WHERE parent.id = :previous_parent AND parent.account_id = :account
                  AND (:same_path OR substr(parent.path, 1, length(:expected_prefix)) != :expected_prefix)))
             AND (:same_path OR NOT EXISTS (SELECT 1 FROM folders conflict
                WHERE conflict.account_id = :account AND conflict.id != :folder
                    AND (conflict.path = :previous_path OR (
                        substr(conflict.path, 1, length(:previous_prefix)) = :previous_prefix
                        AND EXISTS (SELECT 1 FROM protocol_folder_sync_states AS list
                            WHERE list.account_id = conflict.account_id AND list.folder_id = conflict.id
                              AND list.kind = :hierarchy_kind AND list.state = :separator)))))",
        rusqlite::named_params! {
            ":folder": folder, ":account": account, ":previous_parent": snapshot.previous_parent,
            ":expected_parent": snapshot.expected_parent, ":previous_path": snapshot.previous_path,
            ":expected_path": snapshot.expected_path, ":same_path": snapshot.previous_path == snapshot.expected_path,
            ":expected_prefix": expected_prefix, ":previous_prefix": previous_prefix,
            ":hierarchy_kind": super::protocol_sync_state::IMAP_HIERARCHY,
            ":separator": snapshot.separator.map(|separator| separator.to_string()),
        },
    ).map_err(|error| storage_error(&error))?;
    if changed > 0
        && let Some(separator) = snapshot
            .separator
            .filter(|_| snapshot.previous_path != snapshot.expected_path)
    {
        super::folders_lifecycle::rewrite_imap_descendant_paths(
            tx,
            account,
            &snapshot.expected_path,
            &snapshot.previous_path,
            separator,
        )?;
    }
    Ok(changed > 0)
}
