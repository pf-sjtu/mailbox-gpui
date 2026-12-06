#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::collapsible_if, reason = "策略判定短路径折叠可读性更低")]

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::sync_commands::{
    build_imap_client, load_account, load_or_infer_server_config, login_username,
    resolve_imap_credentials_fresh,
};
#[allow(unused_imports)]
pub(crate) use async_trait::async_trait;
pub(crate) use mailbox_backends::{
    AsyncImapClient, EwsAuth, EwsClient, EwsConnectionConfig, MailBackend, build_mime_message,
};
pub(crate) use mailbox_core::{
    AppConfig, AppError, AppPaths, AppResult, ImapAuthKind, ImapMessageUid, OutboxOperation,
    OutboxOperationKind, ProtocolKind,
};
#[allow(unused_imports)]
pub(crate) use mailbox_storage::{MailboxStore, OutboxReconciliationResult};
pub(crate) use mailbox_sync::{
    imap::{ImapBackendAuth, ImapMailboxBackend},
    outbox::{
        BackendOutboxExecutor, BackendResolver, OutboxReplayExecutor, OutboxReplayPolicy,
        OutboxReplayReport, PlannedOutboxAction, plan_outbox_action,
    },
};
pub(crate) use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[allow(unused_imports)]
pub(crate) use uuid::Uuid;

mod exec_ews;
mod exec_ews_helpers;
mod exec_imap;
mod exec_imap_prep;
mod executor;
mod failure;
mod verify_ews;
#[allow(unused_imports)]
pub(crate) use executor::*;
use failure::record_outbox_failure;
mod replay;
#[cfg(test)]
mod replay_test;
#[cfg(test)]
pub(crate) use replay_test::*;
mod scheduled;
#[allow(unused_imports)]
pub(crate) use replay::*;
pub use replay::{outbox_replay_now, spawn_outbox_worker};
#[cfg(test)]
pub(crate) use scheduled::periodic_worker;
use scheduled::scheduled_worker_loop;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
#[allow(unused_imports)]
pub use types::{wake_outbox_worker, wake_scheduled_worker};
#[cfg(test)]
mod tests;

#[cfg(test)]
mod b5b_prepare;
