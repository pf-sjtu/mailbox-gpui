#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{
    AppendReceipt, BackendCapabilities, BackendFeatureSet, FlagCapability, FlagPatch,
    FolderCapability, MailBackend, MoveCapability, MoveReceipt, OutboundMessage, PushCapability,
    SendCapability, SendReceipt,
};
pub(crate) use async_native_tls::{TlsConnector, TlsStream};
pub(crate) use async_trait::async_trait;
pub(crate) use mailbox_core::{
    AccountId, AppError, AppResult, EmailAddress, Folder, FolderId, MessageEnvelope, MessageId,
    ProtocolKind, SocketSecurity, SpecialUse,
};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
pub(crate) use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf},
    net::TcpStream,
};
pub(crate) use uuid::Uuid;

mod backend;
#[allow(unused_imports)]
pub(crate) use backend::*;
pub use backend::{Pop3Backend, pop3_capabilities};
mod client;
pub use client::Pop3Client;
#[allow(unused_imports)]
pub(crate) use client::*;
mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod ids;
#[allow(unused_imports)]
pub(crate) use ids::*;
mod parse;
#[allow(unused_imports)]
pub(crate) use parse::*;
pub use parse::{
    parse_list_lines, parse_multiline_response_lines, parse_single_line_response, parse_uidl_lines,
};
mod session;
#[allow(unused_imports)]
pub(crate) use session::*;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{Pop3Auth, Pop3BackendAuth, Pop3ConnectionConfig, Pop3MessageMeta, Pop3Stat};
#[cfg(test)]
mod tests;
