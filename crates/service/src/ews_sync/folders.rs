use super::*;

pub(crate) const DISTINGUISHED_PATHS: &[&str] =
    &["inbox", "sentitems", "drafts", "deleteditems", "junkemail"];

pub(crate) fn ensure_exchange_folders(
    store: &MailboxStore,
    account_id: Uuid,
) -> Result<Vec<Folder>, String> {
    let existing = store
        .list_remote_folders(account_id)
        .map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    for (order, seed) in distinguished_folder_seeds().into_iter().enumerate() {
        if let Some(folder) = existing
            .iter()
            .find(|f| f.path.eq_ignore_ascii_case(&seed.path))
            .cloned()
        {
            out.push(folder);
            continue;
        }
        let special = seed.special_use.as_deref().and_then(parse_special_use);
        let folder = Folder {
            id: Uuid::new_v5(
                &account_id,
                format!("mailbox:ews:folder:{}", seed.path).as_bytes(),
            ),
            account_id,
            name: seed.display_name.clone(),
            path: seed.path.clone(),
            special_use: special,
            subscribed: true,
            parent_id: None,
        };
        let folder = store
            .upsert_remote_folder(&folder)
            .map_err(|error| error.to_string())?;
        let _ = store.upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
            folder_id: folder.id,
            color: None,
            local_only: false,
            sort_order: Some(i64::try_from(order).unwrap_or(i64::MAX)),
        });
        out.push(folder);
    }
    Ok(out)
}

/// `FindFolder` 刷新真实树，并与种子夹合并后返回待同步列表。
pub(crate) fn persist_exchange_folder_tree(
    store: &MailboxStore,
    account_id: Uuid,
    remote: &[mailbox_backends::ews::EwsFolder],
) -> Result<Vec<Folder>, String> {
    // 始终保证 5 个标准夹存在
    let mut out = ensure_exchange_folders(store, account_id)?;

    let existing = store
        .list_remote_folders(account_id)
        .map_err(|error| error.to_string())?;
    let mut sort_base = i64::try_from(out.len()).unwrap_or(i64::MAX);
    for remote_folder in remote {
        // 已由种子覆盖的 special_use：不重复插入第二份收件箱
        if let Some(su) = remote_folder.special_use.as_deref()
            && out
                .iter()
                .any(|f| f.special_use.is_some_and(|s| s.as_str() == su))
        {
            // 可选：把服务端 FolderId 记到同 special 的 path 旁路——本阶段跳过，标准夹继续用 distinguished
            continue;
        }
        let Some(folder_id) = remote_folder.folder_id.as_ref().filter(|s| !s.is_empty()) else {
            continue;
        };
        let path = format!("ews:{folder_id}");
        if existing.iter().any(|f| f.path == path) || out.iter().any(|f| f.path == path) {
            continue;
        }
        // 与已有同名种子夹（中文名）跳过
        if out
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(&remote_folder.display_name))
        {
            continue;
        }
        let special = remote_folder
            .special_use
            .as_deref()
            .and_then(parse_special_use);
        let folder = Folder {
            id: Uuid::new_v5(&account_id, format!("mailbox:ews:folder:{path}").as_bytes()),
            account_id,
            name: remote_folder.display_name.clone(),
            path: path.clone(),
            special_use: special,
            subscribed: true,
            parent_id: None,
        };
        let folder = store
            .upsert_remote_folder(&folder)
            .map_err(|error| error.to_string())?;
        sort_base += 1;
        let _ = store.upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
            folder_id: folder.id,
            color: None,
            local_only: false,
            sort_order: Some(sort_base),
        });
        out.push(folder);
    }

    // 第二遍：用 EWS ParentFolderId → 本地 parent_id
    let all_now = store
        .list_remote_folders(account_id)
        .map_err(|error| error.to_string())?;
    let id_by_ews_path: HashMap<String, Uuid> = all_now
        .iter()
        .filter(|f| f.path.starts_with("ews:"))
        .map(|f| (f.path.clone(), f.id))
        .collect();
    for remote_folder in remote {
        let Some(fid) = remote_folder.folder_id.as_ref() else {
            continue;
        };
        let path = format!("ews:{fid}");
        let Some(&local_id) = id_by_ews_path.get(&path) else {
            continue;
        };
        let parent_local = remote_folder
            .parent_folder_id
            .as_ref()
            .map(|pid| format!("ews:{pid}"))
            .and_then(|pp| id_by_ews_path.get(&pp).copied());
        let _ = store.set_folder_parent(local_id, parent_local);
    }

    // 重新读库：含历史已同步的自定义夹
    let all = store
        .list_remote_folders(account_id)
        .map_err(|error| error.to_string())?;
    Ok(all.into_iter().filter(|f| f.subscribed).collect())
}

pub(crate) fn parse_special_use(value: &str) -> Option<SpecialUse> {
    match value {
        "inbox" => Some(SpecialUse::Inbox),
        "sent" => Some(SpecialUse::Sent),
        "drafts" => Some(SpecialUse::Drafts),
        "trash" => Some(SpecialUse::Trash),
        "junk" => Some(SpecialUse::Junk),
        "archive" => Some(SpecialUse::Archive),
        _ => None,
    }
}

/// 验证时若已有密码，立即种文件夹，避免侧栏空白。
pub(crate) fn seed_exchange_folders_if_needed(
    store: &MailboxStore,
    account_id: Uuid,
) -> Result<(), String> {
    let _ = ensure_exchange_folders(store, account_id)?;
    Ok(())
}
