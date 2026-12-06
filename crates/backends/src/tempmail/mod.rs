#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use mailbox_core::{AppError, AppResult};
pub(crate) use reqwest::StatusCode;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::fmt::Write as _;

mod client;
mod client_admin;
mod client_global;
mod codes;
pub use codes::extract_verification_codes;
mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod parse_admin;
#[allow(unused_imports)]
pub(crate) use parse_admin::*;
pub use parse_admin::{parse_address_senders, parse_admin_addresses, parse_admin_users};
mod parse_mail;
#[allow(unused_imports)] // trait 方法解析需要作用域内 trait
pub(crate) use parse_mail::*;
#[allow(unused_imports)] // trait 方法解析需要作用域内 trait
pub(crate) use parse_mail::*;
pub use parse_mail::{parse_mail_detail, parse_mails, parse_sendbox, parse_settings};
mod send;
#[allow(unused_imports)]
pub(crate) use send::*;
pub use send::{new_address_body, parse_send_result, send_mail_body};
mod types;
pub use types::{
    TempMailAddressCreated, TempMailAddressSender, TempMailAdminAddress, TempMailAdminPage,
    TempMailAdminUser, TempMailAiExtract, TempMailClient, TempMailMessage, TempMailSendRequest,
    TempMailSendResult, TempMailSentMessage, TempMailServiceConfig, TempMailSettings,
};
#[cfg(test)]
mod global_tests;
#[cfg(test)]
mod tests;
