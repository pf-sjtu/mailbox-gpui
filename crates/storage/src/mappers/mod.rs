//! storage 内部辅助：row 映射、各枚举解析、校验、vCard/iCal、搜索高亮等。
//! 从 lib.rs 抽出以降低单文件体量；与 lib.rs 同属 crate 内部实现。
#![allow(unused_imports)]
#![allow(clippy::wildcard_imports)]

pub(crate) use super::*;
use crate::AppSecretStore;
pub(crate) use jieba_rs::Jieba;
pub(crate) use mailbox_core::{
    Account, AccountProxyConfig, AccountServerConfig, AccountStatus, AppConfig, AppPaths,
    BayesLabel, BayesTokenCounts, CalendarEvent, CalendarInviteResponse, CalendarInviteResult,
    CalendarReminder, CalendarReminderMethod, CalendarSyncConflict, CalendarSyncOperation,
    CalendarSyncOperationKind, CalendarSyncOperationStatus, CalendarSyncProviderKind,
    CalendarSyncState, CredentialKind, CredentialTarget, CryptoKeyKind, CryptoKeyRecord,
    CryptoTrustLevel, DoNotDisturbSchedule, Folder, FolderLocalMeta, ForwardStatus, ForwardTarget,
    Identity, ImapFolderState, ImapMessageUid, JmapAccountState, JmapMessageMapping, MailRule,
    MailTemplate, MessageEnvelope, NewMailNotification, NewMailNotificationDecision,
    NotificationMode, NotificationPreference, NotificationPriority, OutboxOperation,
    OutboxOperationKind, OutboxOperationStatus, ProxyKind, RuleMatchKind, SavedSearch,
    ScheduledSend, ScheduledSendStatus, SenderFilter, SenderFilterKind, SenderFilterScope,
    Signature, SocketSecurity, SpecialUse, TaskItem, TaskPriority, TaskStatus,
    TempMailLocalAddress, ThreadSummary, compute_thread_id, normalize_thread_subject,
};
pub(crate) use mailbox_core::{AppError, AppResult};
pub(crate) use mailbox_core::{
    Contact, ContactAutocompleteSuggestion, ContactEmail, ContactEmailKind, ContactGroup,
    ContactGroupExpansion, ContactGroupMember, ContactImportResult, ContactPhone, ContactPhoneKind,
    ContactRecord, ContactSource, EmailAddress,
};
pub(crate) use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
pub(crate) use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};

mod blob;
pub(crate) use blob::*;
pub use blob::{BlobStore, derive_blob_key};
#[cfg(feature = "sqlcipher")]
mod blob_cipher_stream;
mod blob_fs;
pub(crate) use blob_fs::*;
mod errors;
pub(crate) use errors::*;
mod ical;
pub(crate) use ical::*;
mod misc;
pub(crate) use misc::*;
mod parse_enums;
pub(crate) use parse_enums::*;
mod rows;
pub(crate) use rows::*;
mod rows2;
pub(crate) use rows2::*;
mod search_page_sql;
pub(crate) use search_page_sql::*;
mod search_sql;
pub(crate) use search_sql::*;
pub(crate) mod tokenize;
pub(crate) use tokenize::*;
mod validate;
pub(crate) use validate::*;
mod vcard;
pub(crate) use vcard::*;
