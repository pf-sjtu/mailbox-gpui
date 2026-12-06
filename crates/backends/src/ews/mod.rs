#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use base64::Engine as _;
pub(crate) use base64::engine::general_purpose::STANDARD as BASE64;
pub(crate) use mailbox_core::{AppError, AppResult};
pub(crate) use reqwest::StatusCode;
pub(crate) use reqwest::header::{AUTHORIZATION, HeaderValue, WWW_AUTHENTICATE};

mod client;
mod folder_req;
mod item_ops;
mod mime;
mod move_identity;
mod ops;
mod preview;
mod recipient_ops;
mod sync_items;
mod transport;
pub use folder_req::{
    build_find_folder_request, build_move_folder_request, distinguished_folder_seeds,
    heuristic_special_use, is_mail_folder_class, parse_find_folder_response,
};
pub use sync_items::{EwsFolderChange, EwsFolderChanges};
mod item_req;
pub use item_req::{
    build_copy_item_request, build_create_item_save_draft_request, build_create_item_send_request,
    build_delete_item_request, build_find_item_by_folder_id_request, build_find_item_request,
    build_get_item_id_only_request, build_get_item_identity_request, build_get_item_request,
    build_mark_read_request, build_move_item_request, build_update_item_flags_request,
};
mod item_resp;
pub use item_resp::{
    parse_copy_item_response, parse_create_item_save_draft_response,
    parse_create_item_send_response, parse_delete_item_response, parse_get_item_body,
    parse_get_item_identity_response, parse_items_response, parse_move_item_response,
};
mod ntlm;
pub use ntlm::split_ntlm_identity;
#[allow(unused_imports)]
pub(crate) use ntlm::*;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    EwsAuth, EwsBody, EwsClient, EwsConnectionConfig, EwsFolder, EwsItem, EwsItemIdentity,
};
mod xml;
#[allow(unused_imports)]
pub(crate) use xml::*;
#[cfg(test)]
mod tests;
