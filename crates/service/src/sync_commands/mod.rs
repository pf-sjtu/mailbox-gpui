#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

pub use body::message_cancel_body;
pub use body_preview::{
    MessageBodyPreviewDto, ReaderBodyResult, message_get_body_preview, message_open_reader,
    message_open_reader_with_progress,
};
pub use dto::{ImapReconciliationOutcome, ReplyHeadersDto, SyncProgressEventDto};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use crate::platform::AppHost;
#[allow(unused_imports)]
pub(crate) use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
#[allow(unused_imports)]
pub(crate) use mail_parser::{MessageParser, MimeHeaders};
pub(crate) use mailbox_backends::{
    AsyncImapClient, EwsClient, EwsConnectionConfig, ImapConnectionConfig, ProxyTunnelTarget,
};
pub(crate) use mailbox_core::{
    Account, AccountServerConfig, AccountStatus, AppPaths, CredentialKind, CredentialTarget,
    Folder, ImapAuthKind, MailServerOverrides, ProtocolKind, SecretStore, SpecialUse,
};
use mailbox_storage::AppSecretStore;
#[allow(unused_imports)]
pub(crate) use mailbox_storage::{BlobStore, MailboxStore};
pub(crate) use mailbox_sync::imap::{
    ImapAuth, ImapBackendAuth, ImapFolderSyncRequest, ImapMailboxBackend, SharedImapSession,
};
#[allow(unused_imports)]
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
    time::Duration,
};
#[allow(unused_imports)]
pub(crate) use uuid::Uuid;
#[allow(unused_imports)]
pub(crate) use {creds::*, parse::*};
mod creds;
mod jmap_sync;
mod parse;

pub mod archive;
pub mod attachment;
mod body;
pub(crate) mod body_cache;
#[cfg(test)]
mod body_cache_tests;
mod body_preview;
mod body_requests;
pub use body::message_get_body;
#[allow(unused_imports)]
pub(crate) use body::*;
mod dto;
#[allow(unused_imports)]
pub(crate) use dto::*;
pub use dto::{
    AccountRevalidateDto, AccountSyncReportDto, AccountSyncRequestDto, CharsetRepairFailure,
    FolderSyncReportDto, MailAttachmentDto, MessageBodyDto, MessageBodyRequestDto,
};
mod ews_charset;
mod progress;
#[allow(unused_imports)]
pub(crate) use progress::*;
mod reader_diagnostic;
pub(crate) use reader_diagnostic::run_reader_diagnostic;
mod revalidate;
pub mod source;
pub use revalidate::account_revalidate;
#[allow(unused_imports)]
pub(crate) use revalidate::*;
mod sync_now;
pub use sync_now::account_sync_now;
#[allow(unused_imports)]
pub(crate) use sync_now::*;
#[cfg(test)]
mod tests;
