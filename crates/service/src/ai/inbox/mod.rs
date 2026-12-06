#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

#[allow(unused_imports)]
use super::*;
pub(crate) use mailbox_core::{
    AppConfig, AppPaths, LlmChatMessage, LlmChatRequest, LlmClientConfig, LlmRole,
    LlmToolDefinition, inbox_summary_submit_tool,
};
use mailbox_storage::AppSecretStore;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::collections::HashSet;
pub(crate) use std::fs;
pub(crate) use std::path::PathBuf;
pub(crate) use std::time::{SystemTime, UNIX_EPOCH};
pub(crate) use uuid::Uuid;

mod batches;
pub(crate) use batches::*;
mod cache;
pub(crate) use cache::*;
mod retry;
pub(crate) use retry::clear_inbox_summary_retry;
mod run;
pub(crate) use run::*;
mod text;
pub(crate) use text::*;
mod types;
pub(crate) use types::*;
#[cfg(test)]
mod tests;
