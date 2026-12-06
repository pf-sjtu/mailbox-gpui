#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use async_trait::async_trait;
pub(crate) use mailbox_backends::{
    AppendReceipt, AsyncImapClient, BackendCapabilities, BackendFeatureSet, FlagCapability,
    FlagPatch, FolderCapability, FolderCycleOutcome, IdleSyncTrigger, ImapEnvelope,
    ImapEnvelopeBatchConsumer, ImapFetchDirective, ImapMailboxStatus, ImapMoveOutcome, ImapSession,
    ImapTextBodyFetch, ImapUidFlags, MailBackend, MoveCapability, MoveReceipt, OutboundMessage,
    PushCapability, ReconcileFlagsPlan, SendCapability, SendReceipt, VerifiedImapReconciliation,
    VerifiedReconcilePlan,
};
pub(crate) use mailbox_core::{
    AccountId, AppError, AppResult, EmailAddress, Folder, ImapAuthKind, ImapFolderState,
    ImapMessageUid, MessageEnvelope, MessageId, ProtocolKind,
};
pub(crate) use mailbox_storage::{BlobStore, DbService, ImapEnvelopeIngest, MailboxStore};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};
pub(crate) use uuid::Uuid;

mod backend;
mod move_commit;
pub use backend::{ImapBackendSource, ImapMailboxBackend};
mod client;
mod consumer;
#[allow(unused_imports)]
pub(crate) use consumer::*;
mod convert;
#[allow(unused_imports)]
pub(crate) use convert::*;
pub use convert::{envelope_ingest, imap_since_date_days_ago};
mod helpers;
#[allow(unused_imports)]
pub(crate) use helpers::*;
mod reconcile;
pub use reconcile::{
    reconcile_apply_flags, reconcile_imap_folder_changes, reconcile_imap_folder_with_service,
};
pub(crate) use reconcile::{reconcile_apply_verified, reconciled_modseq, set_reconciled_modseq};
mod search_since;
#[allow(unused_imports)]
pub(crate) use search_since::*;
mod session;
pub use session::SharedImapSession;
mod source;
pub use source::ImapSource;
mod sync;
pub use sync::{
    sync_imap_folder_cycle, sync_imap_folder_from_idle_trigger, sync_imap_folder_incremental,
    sync_imap_folder_with_service,
};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    DEFAULT_IMAP_BATCH_LIMIT, ImapAuth, ImapBackendAuth, ImapFolderSyncRequest,
    ImapReconcileReport, ImapSyncReport, VerifiedReconcileMode,
};
#[cfg(test)]
mod tests;
