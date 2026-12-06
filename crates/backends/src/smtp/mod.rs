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
pub(crate) use lettre::{
    Address, SmtpTransport, Transport,
    address::Envelope,
    error::Error as LettreError,
    transport::smtp::{Error as SmtpError, authentication::Credentials},
};
pub(crate) use mail_builder::{MessageBuilder, headers::text::Text};
pub(crate) use mailbox_core::{
    AppError, AppResult, EmailAddress, Folder, FolderId, MessageEnvelope, MessageId, ProtocolKind,
    SocketSecurity,
};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::time::Duration;
pub(crate) use uuid::Uuid;

mod client;
pub use client::validate_smtp_envelope;
#[allow(unused_imports)]
pub(crate) use client::*;
mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod mime;
#[allow(unused_imports)]
pub(crate) use mime::*;
pub use mime::{build_mime_message, build_mime_message_with_id, generate_rfc822_message_id};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{SmtpAuth, SmtpBackend, SmtpBackendAuth, SmtpClient, SmtpConnectionConfig};
#[cfg(test)]
mod tests;
