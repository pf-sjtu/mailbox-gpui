use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, HeaderMap};

use super::{AppError, AppResult, OAuthTokenSet, TokenField, TokenResponse, oauth_network_error};

// RFC 6749 §5.2 的令牌端点拒绝码。仅返回应用自身的错误码和固定说明。
const TOKEN_REJECTIONS: [(&str, &str, &str); 6] = [
    (
        "invalid_request",
        "OAUTH_INVALID_REQUEST",
        "OAuth token request was invalid",
    ),
    (
        "invalid_client",
        "OAUTH_INVALID_CLIENT",
        "OAuth client authentication was rejected",
    ),
    (
        "invalid_grant",
        "OAUTH_INVALID_GRANT",
        "OAuth authorization grant was invalid or expired",
    ),
    (
        "unauthorized_client",
        "OAUTH_UNAUTHORIZED_CLIENT",
        "OAuth client is not authorized for this grant",
    ),
    (
        "unsupported_grant_type",
        "OAUTH_UNSUPPORTED_GRANT_TYPE",
        "OAuth grant type is unsupported",
    ),
    (
        "invalid_scope",
        "OAUTH_INVALID_SCOPE",
        "OAuth scope was rejected",
    ),
];

/// 判断错误是否来自 OAuth 客户端验证过的明确令牌拒绝回执。
#[must_use]
pub fn is_definitive_oauth_token_rejection(error: &AppError) -> bool {
    matches!(error, AppError::Auth { code, retryable: false, .. }
        if TOKEN_REJECTIONS.iter().any(|(_, known, _)| code == known))
}

pub(super) fn is_json_response(headers: &HeaderMap) -> bool {
    let values = headers.get_all(CONTENT_TYPE);
    let mut types = values.iter();
    let is_json = types
        .next()
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            let media_type = value.split(';').next().unwrap_or_default();
            media_type.trim().eq_ignore_ascii_case("application/json")
        });
    is_json && types.next().is_none()
}

pub(super) fn parse_token_response(
    status: StatusCode,
    authoritative_json: bool,
    body: &[u8],
) -> AppResult<OAuthTokenSet> {
    if status.is_redirection() {
        return Err(uncertain_response(status));
    }
    let reply: TokenResponse = std::str::from_utf8(body)
        .ok()
        .and_then(|text| serde_json::from_str(text).ok())
        .ok_or_else(|| {
            oauth_network_error(
                "OAUTH_TOKEN_JSON_INVALID",
                "OAuth token response was not valid UTF-8 JSON",
            )
        })?;
    if !status.is_success() || reply.error.is_some() {
        if authoritative_json
            && matches!(reply.access_token, TokenField::Absent)
            && matches!(reply.refresh_token, TokenField::Absent)
            && let Some(error) = reply.error.as_deref()
            && (status == StatusCode::BAD_REQUEST
                || status == StatusCode::UNAUTHORIZED && error == "invalid_client")
            && let Some((_, code, message)) = TOKEN_REJECTIONS
                .iter()
                .find(|(known, _, _)| error == *known)
        {
            return Err(AppError::Auth {
                code: (*code).to_owned(),
                message: (*message).to_owned(),
                retryable: false,
            });
        }
        return Err(uncertain_response(status));
    }
    let access_token = reply
        .access_token
        .into_value()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::Auth {
            code: "OAUTH_ACCESS_TOKEN_MISSING".to_owned(),
            message: "OAuth token response did not include a non-empty access_token".to_owned(),
            retryable: false,
        })?;
    Ok(OAuthTokenSet {
        access_token,
        refresh_token: reply
            .refresh_token
            .into_value()
            .filter(|value| !value.trim().is_empty()),
        token_type: reply.token_type,
        expires_in: reply.expires_in,
        scope: reply.scope,
    })
}

fn uncertain_response(status: StatusCode) -> AppError {
    oauth_network_error(
        "OAUTH_TOKEN_RESPONSE_UNCERTAIN",
        &format!(
            "OAuth token endpoint returned an unconfirmed result (HTTP {})",
            status.as_u16()
        ),
    )
}
