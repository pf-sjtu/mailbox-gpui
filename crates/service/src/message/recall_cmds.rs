use super::*;

/// 读取撤回能力。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub fn message_recall_capability(
    request: MessageRecallRequestDto,
) -> Result<MessageRecallCapabilityDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .read_blocking(move |store| {
            Ok(message_recall_capability_for_store(store, &config, request))
        })
        .map_err(|error| error.to_string())?
}

/// 读取撤回。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub fn message_recall(request: MessageRecallRequestDto) -> Result<MessageRecallResultDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write_blocking(move |store| Ok(execute_message_recall(store, &config, request)))
        .map_err(|error| error.to_string())?
}
