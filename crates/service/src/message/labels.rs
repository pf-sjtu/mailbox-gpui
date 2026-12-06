//! 邮件标签的匹配、显示与维护。

use crate::*;

/// 读取标签目录。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn message_label_catalog(account_id: Uuid) -> Result<Vec<String>, String> {
    crate::require_app_unlocked()?;
    crate::system::with_db_read(move |store| store.local_label_catalog(account_id))
}

/// 标签匹配请求参数。
#[derive(Deserialize)]
pub struct LabelMatchRequest {
    /// 账户标识。
    pub account_id: Uuid,
    /// 标签。
    pub label: String,
    /// 邮件标识列表。
    pub message_ids: Vec<Uuid>,
}

/// 读取标签匹配。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn message_label_match(request: LabelMatchRequest) -> Result<Vec<String>, String> {
    crate::require_app_unlocked()?;
    if request.message_ids.len() > 1_000 {
        return Err("标签筛选每次可检查至多 1000 封邮件".to_owned());
    }
    crate::system::with_db_read(move |store| {
        store.match_local_label(request.account_id, &request.label, &request.message_ids)
    })
}

/// 标签重命名请求参数。
#[derive(Deserialize)]
pub struct LabelRenameRequest {
    /// 账户标识。
    pub account_id: Uuid,
    /// 发件人。
    pub from: String,
    /// 收件人。
    pub to: String,
}

/// 读取标签重命名。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn message_label_rename(request: LabelRenameRequest) -> Result<usize, String> {
    crate::require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    crate::system::with_db_write(move |store| {
        super::require_account_server_write(store, &config, request.account_id)
            .map_err(|error| AppError::validation("MESSAGE_LABEL_ACCOUNT_READ_ONLY", error))?;
        store.rename_local_label(request.account_id, &request.from, &request.to)
    })
}
