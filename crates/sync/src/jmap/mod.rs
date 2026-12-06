#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use async_trait::async_trait;
pub(crate) use mailbox_backends::{
    AppendReceipt, BackendCapabilities, FlagPatch, JmapAuth, JmapBackendAuth, JmapChanges,
    JmapClient, JmapEmail, JmapMailbox, MailBackend, MoveReceipt, OutboundMessage, SendReceipt,
    jmap_capabilities, jmap_email_to_envelope, jmap_folder_id, jmap_mailbox_to_folder,
};
pub(crate) use mailbox_core::{
    AccountId, AppError, AppResult, Folder, FolderId, JmapAccountState, JmapMessageMapping,
    MessageEnvelope, MessageId,
};
pub(crate) use mailbox_storage::MailboxStore;
pub(crate) use std::sync::{Arc, Mutex, MutexGuard};

mod account;
mod backend;
pub use account::sync_jmap_account;
pub use backend::JmapMailboxBackend;
#[allow(unused_imports)]
pub(crate) use backend::*;
mod source;
#[allow(unused_imports)]
pub(crate) use source::*;
pub use source::{JmapNetworkSource, JmapSource};
mod sync;
#[allow(unused_imports)]
pub(crate) use sync::*;
pub use sync::{sync_jmap_email_changes, sync_jmap_folder_emails, sync_jmap_mailboxes};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    DEFAULT_JMAP_QUERY_LIMIT, JmapChangesReport, JmapEmailSyncReport, JmapFolderSyncRequest,
    JmapMailboxSyncReport,
};
#[cfg(test)]
mod tests;
