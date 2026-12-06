use super::*;

pub(crate) fn folder_move_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    request: FolderMoveRequestDto,
) -> Result<FolderOperationDto, String> {
    store.folder_transaction(
        |error| error.to_string(),
        || move_folder(store, config, request),
    )
}

fn move_folder(
    store: &MailboxStore,
    config: &AppConfig,
    request: FolderMoveRequestDto,
) -> Result<FolderOperationDto, String> {
    let FolderMoveRequestDto {
        folder_id,
        new_parent_id,
        before_folder_id,
        separator: _,
    } = request;
    let folder_id = Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?;
    let new_parent_id = new_parent_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let before_folder_id = before_folder_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let folder = store
        .folder_by_id(folder_id)
        .map_err(|error| error.to_string())?;

    if folder.parent_id != new_parent_id && is_system_folder(store, &folder)? {
        return Err("系统文件夹不可移动".to_owned());
    }
    let parent = new_parent_id
        .map(|id| store.folder_by_id(id))
        .transpose()
        .map_err(|error| error.to_string())?;
    if let Some(parent) = &parent {
        if parent.id == folder_id {
            return Err("不能将文件夹移动到自身下".to_owned());
        }
        if parent.account_id != folder.account_id {
            return Err("不能跨账户移动文件夹".to_owned());
        }
        if store
            .folder_is_self_or_descendant(folder_id, parent.id)
            .map_err(|error| error.to_string())?
        {
            return Err("不能将文件夹移动到其子文件夹下".to_owned());
        }
    }
    if let Some(before_id) = before_folder_id {
        let before = store
            .folder_by_id(before_id)
            .map_err(|error| error.to_string())?;
        if before.account_id != folder.account_id {
            return Err("排序锚点必须在同一账户".to_owned());
        }
        if before.id == folder.id || before.parent_id != new_parent_id {
            return Err("排序锚点必须是目标父级下的另一个文件夹".to_owned());
        }
    }

    let queued = if folder.parent_id == new_parent_id {
        None
    } else {
        reparent_folder(store, config, &folder, parent.as_ref())?
    };

    // 同级排序只改本地排序值。服务端路径可能是不可由显示名重建的标识。
    let mut siblings = store
        .list_folder_children(folder.account_id, new_parent_id)
        .map_err(|error| error.to_string())?;
    siblings.retain(|sibling| sibling.id != folder_id);
    let saved_order = store
        .list_folder_sort_orders(folder.account_id)
        .map_err(|error| error.to_string())?;
    siblings.sort_by_cached_key(|folder| {
        let rank = |f: &Folder| match f.special_use {
            Some(SpecialUse::Inbox) => 0,
            Some(SpecialUse::Drafts) => 1,
            Some(SpecialUse::Sent) => 2,
            Some(SpecialUse::Archive) => 3,
            Some(SpecialUse::Junk) => 4,
            Some(SpecialUse::Trash) => 5,
            Some(_) => 7,
            None => 99,
        };
        (
            saved_order.get(&folder.id).copied().unwrap_or(i64::MAX),
            rank(folder),
            folder.name.to_lowercase(),
            folder.id,
        )
    });
    let insert_at = before_folder_id
        .and_then(|id| siblings.iter().position(|sibling| sibling.id == id))
        .unwrap_or(siblings.len());
    let mut ordered: Vec<Uuid> = siblings.into_iter().map(|sibling| sibling.id).collect();
    ordered.insert(insert_at, folder_id);
    store
        .reorder_folder_siblings(&ordered)
        .map_err(|error| error.to_string())?;

    Ok(FolderOperationDto {
        folder_id: folder_id.to_string(),
        queued_sync_operation_id: queued.map(|id| id.to_string()),
    })
}

fn reparent_folder(
    store: &MailboxStore,
    config: &AppConfig,
    folder: &Folder,
    parent: Option<&Folder>,
) -> Result<Option<Uuid>, String> {
    let new_parent_id = parent.map(|folder| folder.id);
    if is_local_only_folder(store, folder.id)? {
        store
            .set_folder_parent(folder.id, new_parent_id)
            .map_err(|error| error.to_string())?;
        return Ok(None);
    }
    let account = store
        .account_by_id(folder.account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {}", folder.account_id))?;

    let is_ews = account.protocol == ProtocolKind::Exchange;
    let kind = if is_ews {
        OutboxOperationKind::MoveFolder
    } else {
        OutboxOperationKind::RenameFolder
    };
    require_folder_server_operation(store, config, folder.account_id, kind)?;
    if let Some(parent) = parent
        && is_local_only_folder(store, parent.id)?
    {
        return Err("不能将服务端文件夹移入本地专用文件夹".to_owned());
    }

    let previous_sort_order = store
        .folder_local_meta(folder.id)
        .map_err(|error| error.to_string())?
        .and_then(|metadata| metadata.sort_order);

    let separator = if is_ews {
        None
    } else {
        let source = super::ops::require_imap_delimiter(store, folder)?;
        if let Some(parent) = parent
            && super::ops::require_imap_delimiter(store, parent)? != source
        {
            return Err("IMAP_FOLDER_HIERARCHY_MISMATCH".to_owned());
        }
        Some(source)
    };
    let payload = if let Some(separator) = separator {
        // LIST 已提供线上的 modified UTF-7 路径，从该路径保留原始叶名。
        let leaf = folder
            .path
            .rsplit(separator)
            .next()
            .filter(|leaf| !leaf.is_empty())
            .ok_or_else(|| "IMAP_FOLDER_PATH_INVALID".to_owned())?;
        let new_path = parent.map_or_else(
            || leaf.to_owned(),
            |parent| format!("{}{separator}{leaf}", parent.path),
        );
        let payload = (new_path != folder.path)
            .then(|| json!({ "folder_id": folder.id, "from": folder.path, "to": new_path }));
        store
            .reparent_folder_imap(folder.id, new_parent_id, &new_path, separator)
            .map_err(|error| error.to_string())?;
        payload
    } else {
        let payload = ews_reparent_payload(folder, parent)?;
        store
            .reparent_folder_ews(folder.id, new_parent_id)
            .map_err(|error| error.to_string())?;
        Some(payload)
    };

    let Some(mut payload) = payload else {
        return Ok(None);
    };
    payload["reparent_rollback"] = json!({
        "previous_parent": folder.parent_id,
        "expected_parent": new_parent_id,
        "previous_path": folder.path,
        "expected_path": payload.get("to").and_then(serde_json::Value::as_str).unwrap_or(&folder.path),
        "separator": separator,
        "previous_sort_order": previous_sort_order,
    });
    enqueue_folder_server_operation(store, config, folder.account_id, kind, &payload).map(Some)
}

fn ews_reparent_payload(
    folder: &Folder,
    parent: Option<&Folder>,
) -> Result<serde_json::Value, String> {
    let remote_folder_id = ews_remote_id_from_path(&folder.path)
        .ok_or_else(|| "此 Exchange 文件夹缺少可用的服务端标识".to_owned())?;
    let (to_parent_kind, to_parent_remote_id) = match parent {
        None => ("root", None),
        Some(parent) => {
            if let Some(id) = ews_remote_id_from_path(&parent.path) {
                ("folder", Some(id))
            } else if DISTINGUISHED_EWS_PATHS
                .iter()
                .any(|path| parent.path.eq_ignore_ascii_case(path))
            {
                ("distinguished", Some(parent.path.to_ascii_lowercase()))
            } else {
                return Err("目标文件夹不能用于 Exchange 服务端移动".to_owned());
            }
        }
    };
    Ok(json!({
        "folder_id": folder.id,
        "remote_folder_id": remote_folder_id,
        "to_parent_kind": to_parent_kind,
        "to_parent_remote_id": to_parent_remote_id,
    }))
}

pub(crate) const DISTINGUISHED_EWS_PATHS: &[&str] =
    &["inbox", "sentitems", "drafts", "deleteditems", "junkemail"];

pub(crate) fn ews_remote_id_from_path(path: &str) -> Option<String> {
    path.strip_prefix("ews:")
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}
