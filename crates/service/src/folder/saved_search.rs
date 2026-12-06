use super::*;

/// 列出全部虚拟/智能文件夹（保存搜索）。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub async fn saved_search_list() -> Result<Vec<SavedSearchDto>, String> {
    Ok(with_db_read_async(MailboxStore::list_saved_searches)
        .await?
        .into_iter()
        .map(SavedSearchDto::from_saved_search)
        .collect())
}

/// 新建或更新一个保存搜索。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn saved_search_upsert(request: SavedSearchUpsertRequestDto) -> Result<SavedSearchDto, String> {
    let SavedSearchUpsertRequestDto {
        id,
        name,
        account_id,
        query,
        color,
        sort_order,
    } = request;
    let id = id
        .map(|raw| Uuid::parse_str(&raw))
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_else(Uuid::new_v4);
    let account_id = account_id
        .map(|raw| Uuid::parse_str(&raw))
        .transpose()
        .map_err(|error| error.to_string())?;
    let search = mailbox_core::SavedSearch {
        id,
        name,
        account_id,
        query,
        color,
        sort_order,
    };
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_saved_search(&search)
        .map_err(|error| error.to_string())?;
    Ok(SavedSearchDto::from_saved_search(search))
}

/// 删除一个保存搜索。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn saved_search_delete(request: SavedSearchDeleteRequestDto) -> Result<bool, String> {
    let SavedSearchDeleteRequestDto { id } = request;
    let id = Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .delete_saved_search(id)
        .map_err(|error| error.to_string())
}
