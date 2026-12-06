use super::*;

pub(crate) fn folder_set_subscription_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    folder_id: Uuid,
    subscribed: bool,
) -> Result<(), String> {
    let folder = store
        .folder_by_id(folder_id)
        .map_err(|error| error.to_string())?;
    let local_only = is_local_only_folder(store, folder_id)?;
    let account = store
        .account_by_id(folder.account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {}", folder.account_id))?;
    let remote_subscription = !local_only && account.protocol == ProtocolKind::ImapSmtp;
    if remote_subscription {
        require_folder_server_operation(
            store,
            config,
            folder.account_id,
            OutboxOperationKind::SetFolderSubscription,
        )?;
    }
    store
        .update_folder_subscription(folder_id, subscribed)
        .map_err(|error| error.to_string())?;
    if !remote_subscription {
        return Ok(());
    }
    let _ = enqueue_folder_server_operation(
        store,
        config,
        folder.account_id,
        OutboxOperationKind::SetFolderSubscription,
        &json!({
            "folder_id": folder_id,
            "path": folder.path,
            "subscribed": subscribed,
        }),
    )?;
    Ok(())
}

pub(crate) fn folder_create_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    request: FolderCreateRequestDto,
) -> Result<FolderOperationDto, String> {
    let FolderCreateRequestDto {
        account_id,
        parent_path,
        name,
        separator: _,
        special_use,
        local_only,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let special_use = special_use.as_deref().map(parse_special_use).transpose()?;
    if !local_only {
        require_folder_server_operation(
            store,
            config,
            account_id,
            OutboxOperationKind::CreateFolder,
        )?;
    }
    let parent = if parent_path.is_empty() {
        None
    } else {
        let folders = store
            .list_folders(account_id)
            .map_err(|error| error.to_string())?;
        let parent = folders
            .into_iter()
            .find(|folder| folder.path == parent_path);
        match parent {
            Some(folder) => {
                if !local_only && is_local_only_folder(store, folder.id)? {
                    return Err("不能在本地专用文件夹下创建服务端文件夹".to_owned());
                }
                Some(folder)
            }
            None => {
                return Err(format!("parent folder not found for path: {parent_path}"));
            }
        }
    };
    let folder_id = Uuid::new_v4();
    let delimiter = if local_only {
        None
    } else if let Some(parent) = &parent {
        Some(require_imap_delimiter(store, parent)?)
    } else {
        root_imap_delimiter(store, account_id)?
    };
    let name = folder_leaf_name(&name, delimiter)?;
    let path = match (&parent, delimiter) {
        (Some(parent), Some(delimiter)) => format!("{}{delimiter}{name}", parent.path),
        _ => name.to_owned(),
    };
    let folder = Folder {
        id: folder_id,
        account_id,
        name: name.to_owned(),
        path: if local_only {
            format!("local:{folder_id}")
        } else {
            path.clone()
        },
        special_use,
        subscribed: true,
        parent_id: parent.map(|parent| parent.id),
    };
    if local_only {
        store
            .insert_local_folder(&folder)
            .map_err(|error| error.to_string())?;
        return Ok(FolderOperationDto {
            folder_id: folder_id.to_string(),
            queued_sync_operation_id: None,
        });
    }
    store
        .insert_folder(&folder)
        .map_err(|error| error.to_string())?;
    if let Err(error) = store.set_imap_folder_hierarchy(account_id, folder_id, delimiter) {
        let _ = store.delete_folder_local(folder_id);
        return Err(error.to_string());
    }
    let queued = match enqueue_folder_server_operation(
        store,
        config,
        account_id,
        OutboxOperationKind::CreateFolder,
        &json!({ "folder_id": folder_id, "path": path }),
    ) {
        Ok(id) => id,
        Err(error) => {
            let _ = store.delete_folder_local(folder_id);
            return Err(error);
        }
    };
    Ok(FolderOperationDto {
        folder_id: folder_id.to_string(),
        queued_sync_operation_id: Some(queued.to_string()),
    })
}

pub(crate) fn folder_rename_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    request: FolderRenameRequestDto,
) -> Result<FolderOperationDto, String> {
    store.folder_transaction(
        |error| error.to_string(),
        || rename_folder(store, config, request),
    )
}

fn rename_folder(
    store: &MailboxStore,
    config: &AppConfig,
    request: FolderRenameRequestDto,
) -> Result<FolderOperationDto, String> {
    let FolderRenameRequestDto {
        folder_id,
        new_name,
        separator: _,
    } = request;
    let folder_id = Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?;
    let folder = store
        .folder_by_id(folder_id)
        .map_err(|error| error.to_string())?;
    if is_system_folder(store, &folder)? {
        return Err("系统文件夹不可重命名".to_owned());
    }
    if is_local_only_folder(store, folder_id)? {
        let new_name = folder_leaf_name(&new_name, None)?;
        store
            .rename_local_folder_display_name(folder_id, new_name)
            .map_err(|error| error.to_string())?;
        return Ok(FolderOperationDto {
            folder_id: folder_id.to_string(),
            queued_sync_operation_id: None,
        });
    }
    require_folder_server_operation(
        store,
        config,
        folder.account_id,
        OutboxOperationKind::RenameFolder,
    )?;
    let delimiter = imap_hierarchy(store, &folder)?;
    let new_name = folder_leaf_name(&new_name, delimiter)?;
    let new_path = delimiter
        .and_then(|delimiter| {
            folder
                .path
                .rsplit_once(delimiter)
                .map(|(parent, _)| (parent, delimiter))
        })
        .map_or_else(
            || new_name.to_owned(),
            |(parent, delimiter)| format!("{parent}{delimiter}{new_name}"),
        );
    store
        .rename_folder_local(folder_id, new_name, &new_path, delimiter)
        .map_err(|error| error.to_string())?;
    let queued = enqueue_folder_server_operation(
        store,
        config,
        folder.account_id,
        OutboxOperationKind::RenameFolder,
        &json!({ "folder_id": folder_id, "from": folder.path, "to": new_path }),
    )?;
    Ok(FolderOperationDto {
        folder_id: folder_id.to_string(),
        queued_sync_operation_id: Some(queued.to_string()),
    })
}

fn folder_leaf_name(name: &str, delimiter: Option<char>) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("FOLDER_NAME_EMPTY".to_owned());
    }
    if delimiter.is_some_and(|delimiter| name.contains(delimiter))
        || name.chars().any(char::is_control)
    {
        return Err("FOLDER_NAME_INVALID".to_owned());
    }
    Ok(name)
}

fn imap_hierarchy(store: &MailboxStore, folder: &Folder) -> Result<Option<char>, String> {
    store
        .imap_folder_hierarchy(folder)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "IMAP_FOLDER_HIERARCHY_SYNC_REQUIRED".to_owned())
}

pub(super) fn require_imap_delimiter(
    store: &MailboxStore,
    folder: &Folder,
) -> Result<char, String> {
    imap_hierarchy(store, folder)?.ok_or_else(|| "IMAP_FOLDER_HIERARCHY_MISMATCH".to_owned())
}

fn root_imap_delimiter(store: &MailboxStore, account_id: Uuid) -> Result<Option<char>, String> {
    let folders = store
        .list_remote_folders(account_id)
        .map_err(|error| error.to_string())?;
    if let Some(inbox) = folders
        .iter()
        .find(|folder| folder.path.eq_ignore_ascii_case("INBOX"))
    {
        return imap_hierarchy(store, inbox);
    }
    let mut observed = std::collections::HashSet::new();
    for folder in folders.iter().filter(|folder| folder.parent_id.is_none()) {
        if let Some(delimiter) = store
            .imap_folder_hierarchy(folder)
            .map_err(|error| error.to_string())?
        {
            observed.insert(delimiter);
        }
    }
    match observed.len() {
        0 => Err("IMAP_FOLDER_HIERARCHY_SYNC_REQUIRED".to_owned()),
        1 => Ok(observed.into_iter().flatten().next()),
        _ => Err("IMAP_FOLDER_HIERARCHY_MISMATCH".to_owned()),
    }
}

pub(crate) fn is_local_only_folder(store: &MailboxStore, folder_id: Uuid) -> Result<bool, String> {
    store
        .folder_local_meta(folder_id)
        .map(|meta| meta.is_some_and(|meta| meta.local_only))
        .map_err(|error| error.to_string())
}

pub(crate) fn folder_delete_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    folder_id: Uuid,
) -> Result<(FolderOperationDto, Vec<String>), String> {
    let folder = store
        .folder_by_id(folder_id)
        .map_err(|error| error.to_string())?;
    if is_system_folder(store, &folder)? {
        return Err("系统文件夹不可删除".to_owned());
    }
    let local_only = is_local_only_folder(store, folder_id)?;
    let path = folder.path.clone();
    let account_id = folder.account_id;
    let queued = if local_only {
        None
    } else {
        Some(enqueue_folder_server_operation(
            store,
            config,
            account_id,
            OutboxOperationKind::DeleteFolder,
            &json!({ "folder_id": folder_id, "path": path }),
        )?)
    };
    let (_n, orphans) = match store.delete_folder_local_collect_orphaned_blobs(folder_id) {
        Ok(result) => result,
        Err(error) => {
            if let Some(operation_id) = queued {
                let error_json = serde_json::json!({
                    "category": "storage",
                    "code": "FOLDER_LOCAL_DELETE_FAILED",
                    "message": error.to_string(),
                    "retryable": false,
                })
                .to_string();
                let _ = store.mark_outbox_operation_failed(operation_id, &error_json);
            }
            return Err(error.to_string());
        }
    };
    Ok((
        FolderOperationDto {
            folder_id: folder_id.to_string(),
            queued_sync_operation_id: queued.map(|id| id.to_string()),
        },
        orphans,
    ))
}
