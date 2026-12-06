use super::*;

/// 列出文件夹。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub async fn folder_list(request: FolderListRequestDto) -> Result<Vec<FolderDto>, String> {
    let FolderListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            let local_metadata = store.list_folder_local_metadata(account_id)?;
            let protocol = store
                .account_by_id(account_id)?
                .map(|account| account.protocol);
            store
                .list_folders(account_id)?
                .into_iter()
                .map(|folder| {
                    let metadata = local_metadata.get(&folder.id);
                    let role = protocol
                        .map(|protocol| {
                            folder_role(
                                store,
                                &folder,
                                protocol,
                                metadata.is_some_and(|meta| meta.local_only),
                            )
                        })
                        .transpose()?;
                    let imap_delimiter = if protocol == Some(ProtocolKind::ImapSmtp)
                        && !metadata.is_some_and(|row| row.local_only)
                    {
                        store.imap_folder_delimiter(&folder)?
                    } else {
                        None
                    };
                    let mut dto = FolderDto::from_folder_with_local_meta(folder, metadata);
                    dto.imap_delimiter = imap_delimiter;
                    if let Some(role) = role {
                        dto.can_empty = role.can_empty;
                        dto.system = role.system;
                        dto.can_assign_empty = role.can_assign_empty;
                        dto.user_empty_role = role.user_uid_validity.is_some();
                    }
                    Ok(dto)
                })
                .collect()
        })
        .await
        .map_err(|error| error.to_string())
}

/// 文件夹未读计数。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub async fn folder_unread_counts(
    request: FolderListRequestDto,
) -> Result<Vec<FolderUnreadDto>, String> {
    let FolderListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            Ok(store
                .unread_counts_by_account(account_id)?
                .into_iter()
                .map(|(folder_id, unread)| FolderUnreadDto {
                    folder_id: folder_id.to_string(),
                    unread,
                })
                .collect())
        })
        .await
        .map_err(|error| error.to_string())
}

/// 新增或更新文件夹。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub fn folder_upsert(request: FolderUpsertRequestDto) -> Result<FolderDto, String> {
    let folder = request.into_folder()?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write_blocking(move |store| Ok(FolderDto::from_folder(store.upsert_folder(&folder)?)))
        .map_err(|error| error.to_string())
}

/// 设置订阅。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn folder_set_subscription(request: FolderSetSubscriptionRequestDto) -> Result<(), String> {
    let FolderSetSubscriptionRequestDto {
        folder_id,
        subscribed,
    } = request;
    let folder_id = Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    folder_set_subscription_with_store(&store, &config, folder_id, subscribed)
}

/// 创建文件夹：先写本地缓存，再按需入 outbox 服务端创建（只读账号或仅本地不入队）。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn folder_create(request: FolderCreateRequestDto) -> Result<FolderOperationDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    folder_create_with_store(&store, &config, request)
}

/// 重命名文件夹：只读账号拒绝；本地级联后入 outbox，入队失败则回滚路径。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn folder_rename(request: FolderRenameRequestDto) -> Result<FolderOperationDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    folder_rename_with_store(&store, &config, request)
}

/// 拖拽换父 / 同级重排：同级排序纯本地；换父需服务端写权限，入队失败则回滚父路径。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn folder_move(request: FolderMoveRequestDto) -> Result<FolderOperationDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    folder_move_with_store(&store, &config, request)
}

/// 删除文件夹：系统夹拒绝；远端夹先入 outbox 再删本地，避免只读或入队失败时本地已级联丢失。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn folder_delete(request: FolderDeleteRequestDto) -> Result<FolderOperationDto, String> {
    let FolderDeleteRequestDto { folder_id } = request;
    let folder_id = Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let (dto, orphans) = folder_delete_with_store(&store, &config, folder_id)?;
    if !orphans.is_empty()
        && let Ok(blobs) = BlobStore::open_app_blobs(&paths)
    {
        let _ = blobs.delete_refs(&orphans);
    }
    Ok(dto)
}

/// 设置文件夹彩色标签（纯本地元数据，不同步服务端）。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn folder_set_color(request: FolderSetColorRequestDto) -> Result<(), String> {
    let folder_id = Uuid::parse_str(&request.folder_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let existing = store
        .folder_local_meta(folder_id)
        .map_err(|error| error.to_string())?
        .unwrap_or(mailbox_core::FolderLocalMeta {
            folder_id,
            color: None,
            local_only: false,
            sort_order: None,
        });
    store
        .upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
            color: request.color,
            ..existing
        })
        .map_err(|error| error.to_string())
}
