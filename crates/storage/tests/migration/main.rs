#![allow(clippy::wildcard_imports)]
//! 存储迁移 smoke test。

#[path = "../support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountServerConfig, AccountStatus, AuthType, EmailAddress, Folder, Identity,
    MailServerPreset, MailTemplate, MessageEnvelope, ProtocolKind, Signature, SocketSecurity,
    SpecialUse,
};
use mailbox_storage::{MailboxStore, SCHEMA_VERSION};
use uuid::Uuid;

mod part1;
mod part2;
mod part3;
