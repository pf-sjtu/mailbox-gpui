#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use async_imap::imap_proto::{Address, BodyStructure, ContentDisposition};
pub(crate) use async_imap::{
    extensions::idle::IdleResponse,
    types::{Flag, NameAttribute},
};
pub(crate) use async_native_tls::{TlsConnector, TlsStream};
mod tls_compat;
pub(crate) use futures_util::TryStreamExt;
pub(crate) use mailbox_core::{
    AccountId, AppError, AppResult, Folder, ImapAuthKind, SocketSecurity,
};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::{future::Future, time::Duration};
pub use tls_compat::CompatTlsStream;
pub(crate) use tls_compat::{
    TLS_BACKENDS, TlsBackend, connect_openssl, should_retry_with_openssl, starttls_stage_error,
};
pub(crate) use tokio::net::TcpStream;
pub(crate) use uuid::Uuid;

mod checked_ingress;
mod client;
pub use client::AsyncImapClient;
mod consumer;
pub use consumer::ImapEnvelopeBatchConsumer;
mod cycle;
mod decode;
pub use decode::{decode_rfc2047, decode_with_charset, fix_utf8_mojibake};
mod envelopes;
mod errors;
pub use errors::imap_write_outcome_unknown;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod fetch;
pub use fetch::plan_condstore_flag_commands;
#[allow(unused_imports)]
pub(crate) use fetch::*;
mod flags;
mod folders;
mod message_id_lookup;
pub use message_id_lookup::{
    ImapArchiveCopyLookup, ImapMessageIdLookup, normalize_imap_message_id,
    single_imap_message_id_header,
};
mod misc_ops;
mod move_ops;
mod text_fetch;
#[allow(unused_imports)]
pub(crate) use move_ops::*;
pub use move_ops::{
    infer_copied_uid, plan_imap_move_method, require_imap_uidplus, should_replace_imap_uid,
};
mod movecopy;
mod parse;
mod qresync;
mod remote_attachment;
pub use remote_attachment::{ImapRemoteAttachment, ImapRemoteAttachmentList};
mod write_steps;
#[allow(unused_imports)]
pub(crate) use parse::*;
pub use write_steps::IMAP_EMPTY_MARKED_DELETED;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    FolderCycleOutcome, IMAP_FULL_BODY_BUFFER_LIMIT, ImapConnectionConfig, ImapCopyOutcome,
    ImapEnvelope, ImapFetchDirective, ImapIdleOutcome, ImapMailboxStatus, ImapMoveMethod,
    ImapMoveOutcome, ImapSession, ImapTextBodyFetch, ImapUidFlags, ReconcileFlagsPlan,
    VerifiedImapReconciliation, VerifiedReconcilePlan,
};
#[cfg(test)]
mod tests;
