#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use async_trait::async_trait;
pub(crate) use mailbox_backends::{FlagPatch, MailBackend};
pub(crate) use mailbox_core::{
    AppError, AppResult, FolderId, MessageId, OutboxOperation, OutboxOperationKind,
};
pub(crate) use mailbox_storage::MailboxStore;
pub(crate) use std::sync::Arc;
pub(crate) use uuid::Uuid;

mod executor;
pub use executor::{BackendOutboxExecutor, BackendResolver};
mod misc;
#[allow(unused_imports)]
pub(crate) use misc::*;
mod payload;
#[allow(unused_imports)]
pub(crate) use payload::*;
mod plan;
pub use plan::plan_outbox_action;
mod replay;
pub use replay::{OutboxReplayExecutor, replay_pending_outbox};
mod types;
pub use types::{OutboxReplayPolicy, OutboxReplayReport, PlannedOutboxAction};
#[cfg(test)]
mod tests;
