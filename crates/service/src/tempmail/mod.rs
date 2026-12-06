#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

pub use commands_account::{
    temp_mail_address_delete, temp_mail_adopt_address, temp_mail_create_address,
    temp_mail_pin_to_mailbox, temp_mail_settings, tempmail_config_set, tempmail_config_status,
};
pub use commands_mail::{
    temp_mail_address_list, temp_mail_address_search, temp_mail_fetch, temp_mail_message_detail,
    temp_mail_sendbox,
};
pub use commands_send::{temp_mail_pin_address, temp_mail_send};
pub use global_inbox::{
    CommandResult, GlobalInboxDetailRequest, GlobalInboxItem, GlobalInboxPage,
    GlobalInboxPageRequest, temp_mail_global_inbox_detail, temp_mail_global_inbox_page,
    temp_mail_global_inbox_set_enabled,
};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use mail_parser::MessageParser;
#[allow(unused_imports)]
pub(crate) use mailbox_backends::{OutboundMessage, imap::fix_utf8_mojibake};
pub(crate) use mailbox_core::{
    Account, AccountStatus, AppConfig, AppPaths, AuthType, CredentialKind, CredentialTarget,
    EmailAddress, Folder, Identity, MessageEnvelope, ProtocolKind, SpecialUse,
};
use mailbox_storage::AppSecretStore;
#[allow(unused_imports)]
pub(crate) use mailbox_storage::{BlobStore, MailboxStore};
#[allow(unused_imports)]
pub(crate) use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
pub(crate) use std::time::{SystemTime, UNIX_EPOCH};
#[allow(unused_imports)]
pub(crate) use uuid::Uuid;

mod archive_identity;
mod commands_account;
#[allow(unused_imports)]
pub(crate) use commands_account::*;
mod commands_mail;
mod global_inbox;
#[allow(unused_imports)]
pub(crate) use commands_mail::*;
mod commands_send;
mod send_channels;
mod send_tracking;
#[allow(unused_imports)]
pub(crate) use commands_send::*;
mod consts;
#[allow(unused_imports)]
pub(crate) use consts::*;
mod dto;
#[allow(unused_imports)]
pub(crate) use dto::*;
mod helpers;
#[allow(unused_imports)]
pub(crate) use helpers::*;
mod parse;
#[allow(unused_imports)]
pub(crate) use parse::*;
mod persist;
mod sent_archive;
mod sync;
#[allow(unused_imports)]
pub(crate) use persist::*;
#[allow(unused_imports)]
pub(crate) use sync::*;
