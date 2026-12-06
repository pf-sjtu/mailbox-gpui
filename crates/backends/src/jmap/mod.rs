#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{
    AppendReceipt, BackendCapabilities, BackendFeatureSet, FlagCapability, FlagPatch,
    FolderCapability, MailBackend, MoveCapability, MoveReceipt, OutboundMessage, PushCapability,
    SendCapability, SendReceipt,
};
pub(crate) use async_trait::async_trait;
pub(crate) use mailbox_core::{
    AccountId, AppError, AppResult, EmailAddress, Folder, FolderId, MessageEnvelope, MessageId,
    ProtocolKind,
};
pub(crate) use reqwest::{Client, StatusCode, Url};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use serde_json::{Value, json};
pub(crate) use std::time::Duration;
pub(crate) use uuid::Uuid;

mod backend;
#[allow(unused_imports)]
pub(crate) use backend::*;
pub use backend::{JmapBackend, jmap_capabilities};
mod client;
pub use client::JmapClient;
#[allow(unused_imports)]
pub(crate) use client::*;
mod download;
mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod parse;
#[allow(unused_imports)]
pub(crate) use parse::*;
pub use parse::{jmap_email_to_envelope, jmap_folder_id, jmap_mailbox_to_folder, jmap_message_id};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    JmapAuth, JmapBackendAuth, JmapChanges, JmapConnectionConfig, JmapEmail, JmapMailbox,
    JmapMethodCall, JmapRequest,
};
mod wire;
#[allow(unused_imports)]
pub(crate) use wire::*;
pub use wire::{
    build_email_set_keywords_request, build_email_set_mailbox_request,
    build_email_submission_request, jmap_request, method_call, parse_changes_response,
    parse_email_get_response, parse_email_query_response, parse_email_set_response,
    parse_mailbox_get_response, parse_state_response,
};
#[cfg(test)]
mod tests;
