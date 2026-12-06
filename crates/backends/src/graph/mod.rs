#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use mailbox_core::{
    AccountId, AppError, AppResult, EmailAddress, Folder, FolderId, MessageEnvelope, MessageId,
    SpecialUse,
};
pub(crate) use reqwest::StatusCode;
pub(crate) use serde::Deserialize;
pub(crate) use serde_json::{Value, json};
pub(crate) use uuid::Uuid;

mod backend;
pub use backend::GraphMailBackend;
#[allow(unused_imports)]
pub(crate) use backend::*;
mod client;
pub use client::GraphClient;
#[allow(unused_imports)]
pub(crate) use client::*;
mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod ids;
#[allow(unused_imports)]
pub(crate) use ids::*;
pub use ids::{graph_folder_id, graph_message_id, graph_well_known_special_use};
mod parse;
#[allow(unused_imports)]
pub(crate) use parse::*;
pub use parse::{build_flag_patch, outbound_to_graph_message, parse_folders, parse_messages};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{GRAPH_BASE_URL, GraphAuth, GraphConnectionConfig};
#[cfg(test)]
mod tests;
