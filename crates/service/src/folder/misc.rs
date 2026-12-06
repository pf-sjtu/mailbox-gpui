use super::*;

/// 设置特殊用途。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn folder_set_special_use(request: FolderSetSpecialUseRequestDto) -> Result<(), String> {
    let FolderSetSpecialUseRequestDto {
        folder_id,
        special_use,
    } = request;
    let folder_id = Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?;
    let special_use = special_use.as_deref().map(parse_special_use).transpose()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .set_folder_special_use(folder_id, special_use)
        .map_err(|error| error.to_string())
}

// === 以下 helper 函数从 main.rs 迁入 ===

pub(crate) fn parse_special_use(value: &str) -> Result<SpecialUse, String> {
    SpecialUse::parse(value).ok_or_else(|| format!("unsupported special use: {value}"))
}
