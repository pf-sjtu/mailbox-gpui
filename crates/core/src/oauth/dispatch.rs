use super::{AppError, oauth_network_error};

/// 仅在令牌请求可证实尚未发送时返回 true；不能依据错误说明猜测。
///
/// 仅识别本 OAuth 单次请求产生的构建/连接阶段代码；正文、响应和已发送后的
/// 超时继续保持未知，调用方不能据此重发这些结果不明的请求。
#[must_use]
pub fn oauth_request_was_not_sent(error: &AppError) -> bool {
    matches!(error, AppError::Network { code, .. } if matches!(code.as_str(),
        "OAUTH_CLIENT_BUILD_FAILED" | "OAUTH_REQUEST_BUILD_FAILED" | "OAUTH_CONNECT_FAILED"))
}

pub(super) fn classify_request_failure(error: &reqwest::Error) -> AppError {
    if error.is_builder() {
        oauth_network_error(
            "OAUTH_REQUEST_BUILD_FAILED",
            "OAuth token request could not be constructed",
        )
    } else if error.is_connect() {
        // reqwest 0.13.5 透传 hyper-util 0.1.20 的 Connect 标记，来自连接获取阶段。
        // flow 同时使用全新 client、禁 redirect/retry；不能把后一次连接失败
        // 覆盖前一次已经发送的 OAuth POST。错误 URL/底层说明不进入公开错误。
        oauth_network_error(
            "OAUTH_CONNECT_FAILED",
            "OAuth token connection could not be established",
        )
    } else {
        oauth_network_error(
            "OAUTH_TOKEN_HTTP_FAILED",
            "OAuth token request did not return a response",
        )
    }
}
