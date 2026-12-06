#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{AppError, AppResult};
pub(crate) use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
pub(crate) use oauth2::{CsrfToken, PkceCodeChallenge, Scope};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::time::Duration;

mod flow;
#[allow(unused_imports)]
pub(crate) use flow::*;
pub use flow::{
    build_oauth_authorization_url, build_token_form_body, exchange_oauth_code, oauth_redirect_url,
    refresh_oauth_token, xoauth2_initial_response, xoauth2_initial_response_base64,
};
mod dispatch;
mod response;
pub use dispatch::oauth_request_was_not_sent;
pub use response::is_definitive_oauth_token_rejection;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    OAuthAuthorizationRequest, OAuthProvider, OAuthTokenSet, THUNDERBIRD_GOOGLE_OAUTH_CLIENT_ID,
    THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
};
#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod tests;
