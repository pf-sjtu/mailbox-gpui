#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::items_after_test_module)]

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use crate::platform::AppHost;
pub(crate) use crate::sync_commands::{
    AccountSyncReportDto, FolderSyncReportDto, SyncProgressEventDto, emit_sync_progress,
};
pub(crate) use mailbox_backends::{
    EwsAuth, EwsClient, EwsConnectionConfig, EwsItem, distinguished_folder_seeds,
};
pub(crate) use mailbox_core::{
    Account, AccountServerConfig, EmailAddress, Folder, ImapAuthKind, MessageEnvelope, SpecialUse,
};
#[allow(unused_imports)]
pub(crate) use mailbox_storage::MailboxStore;
#[allow(unused_imports)]
pub(crate) use std::collections::HashMap;
#[allow(unused_imports)]
pub(crate) use std::time::{Duration, SystemTime, UNIX_EPOCH};
#[allow(unused_imports)]
pub(crate) use uuid::Uuid;

mod auth;
#[allow(unused_imports)]
pub(crate) use auth::*;
mod folders;
#[allow(unused_imports)]
pub(crate) use folders::*;
mod items;
#[allow(unused_imports)]
pub(crate) use items::*;
mod pages;
mod parse;
mod recipient_repair;
use pages::sync_folder_pages;
#[allow(unused_imports)]
pub(crate) use parse::*;
pub(crate) use recipient_repair::repair_locally_cached_recipients;
mod sync;
#[allow(unused_imports)]
pub(crate) use sync::*;
#[cfg(test)]
mod b5c_paging_tests;
#[cfg(test)]
mod tests;
