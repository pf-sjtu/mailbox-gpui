//! `SQLite` 存储层入口。
#![allow(clippy::wildcard_imports)]

use jieba_rs::Jieba;
#[cfg(not(any(feature = "ui-harness", feature = "test-secret-store")))]
pub use mailbox_core::NativeCredentialStore as AppSecretStore;
#[cfg(any(feature = "ui-harness", feature = "test-secret-store"))]
mod harness_credentials;
#[cfg(any(feature = "ui-harness", feature = "test-secret-store"))]
pub use harness_credentials::AppSecretStore;

use mailbox_core::{
    Account, AccountProxyConfig, AccountServerConfig, AccountStatus, AppConfig, AppPaths,
    BayesLabel, BayesTokenCounts, CalendarEvent, CalendarInviteResponse, CalendarInviteResult,
    CalendarReminder, CalendarSyncConflict, CalendarSyncOperation, CalendarSyncOperationStatus,
    CalendarSyncProviderKind, CalendarSyncState, CredentialKind, CredentialTarget, CryptoKeyRecord,
    CryptoTrustLevel, DoNotDisturbSchedule, Folder, FolderLocalMeta, ForwardTarget, Identity,
    ImapFolderState, ImapMessageUid, JmapAccountState, JmapMessageMapping, MailRule, MailTemplate,
    MessageEnvelope, NewMailNotification, NewMailNotificationDecision, NewMailToastSummary,
    NotificationPreference, NotificationPriority, OutboxOperation, SavedSearch, ScheduledSend,
    SecretStore, SenderFilter, Signature, SpecialUse, TaskItem, TaskPriority, TaskStatus,
    TempMailLocalAddress, ThreadSummary, compute_thread_id, normalize_thread_subject,
};
use mailbox_core::{AppError, AppResult};
use mailbox_core::{
    Contact, ContactAutocompleteSuggestion, ContactEmail, ContactEmailKind, ContactGroup,
    ContactGroupExpansion, ContactGroupMember, ContactImportResult, ContactPhone, ContactRecord,
    ContactSource,
};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use std::{collections::HashMap, io::Read, path::Path, sync::OnceLock};

/// 当前 schema 版本。v54 分离全文位置索引与压缩列数据。
pub const SCHEMA_VERSION: u32 = 54;
const OUTBOX_MAX_AUTOMATIC_RETRIES: u32 = 5;
static SEARCH_JIEBA: OnceLock<Jieba> = OnceLock::new();
#[derive(Debug)]
struct RecipientCandidate {
    suggestion: ContactAutocompleteSuggestion,
    prefix_match: bool,
    score: f64,
}

/// 会话摘要第二阶段取回的最新信封行。
struct ThreadLatestEnvelope {
    message_id: mailbox_core::MessageId,
    folder_id: mailbox_core::FolderId,
    subject: String,
    snippet: String,
}

mod db_service;
mod read_cancellation;
mod schema;
mod search_query;
mod types;
pub use db_service::DbService;
pub use mappers::tokenize::join_search_values;
use schema::SCHEMA_SQL;
#[allow(clippy::wildcard_imports)]
pub use search_query::*;
pub use store::database_space::DatabaseSpaceOutcome;
pub use store::search_damage::DamagedSearchDocument;
pub use store::{CachedSearchPositions, SearchPositionRepairBatch, truncate_index_body};
pub use store::{EwsRecipientRepairBatch, EwsRecipientRepairCandidate};
#[allow(clippy::wildcard_imports)]
pub use types::*;

/// 常规连接的忙等上限：多账户并行同步时瞬时锁不直接失败。
const DEFAULT_BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// mailbox `SQLite` 存储封装。
pub struct MailboxStore {
    conn: Connection,
    has_cipher_key: bool,
    search_damage: store::search_damage::SearchDamageQueue,
}

impl MailboxStore {
    fn from_connection(conn: Connection) -> Self {
        Self {
            conn,
            has_cipher_key: false,
            search_damage: store::search_damage::SearchDamageQueue::default(),
        }
    }

    #[cfg(feature = "sqlcipher")]
    fn from_keyed_connection(conn: Connection, passphrase: &str) -> AppResult<Self> {
        mappers::apply_cipher_key(&conn, passphrase)?;
        Ok(Self {
            has_cipher_key: true,
            ..Self::from_connection(conn)
        })
    }
}

fn current_unix_epoch_secs() -> Option<i64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_secs()).ok())
}

fn outbox_retry_delay_seconds(attempt: u32, jitter_seconds: i64) -> i64 {
    let exponent = attempt.saturating_sub(1).min(6);
    let base = 5_i64.saturating_mul(1_i64 << exponent).min(300);
    base.saturating_add(jitter_seconds.max(0)).min(300)
}

fn outbox_retry_jitter(operation_id: mailbox_core::OutboxOperationId) -> i64 {
    // 无需 RNG 或额外依赖：按操作 ID 稳定地散布最多 20% 的退避窗口。
    let bytes = operation_id.as_bytes();
    i64::from(bytes[0] % 2)
}

fn enable_foreign_keys(conn: &Connection) -> AppResult<()> {
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(|error| storage_error(&error))?;
    conn.pragma_update(None, "recursive_triggers", true)
        .map_err(|error| storage_error(&error))?;
    let enabled: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .map_err(|error| storage_error(&error))?;
    if enabled == 1 {
        Ok(())
    } else {
        Err(AppError::Storage {
            code: "SQLITE_FOREIGN_KEYS_REQUIRED".to_owned(),
            message: "SQLite foreign key enforcement is not enabled".to_owned(),
            retryable: false,
        })
    }
}

#[allow(clippy::missing_errors_doc)]
mod store;
pub use store::OutboxControl;
pub use store::{
    BodyCacheCursor, BodyCacheEntry, BodyCachePage, CompleteBodyState, ComposeOutboxEntry,
    ComposeRecoveryReceipt, TempMailSendClaim,
};

mod mappers;
#[allow(clippy::wildcard_imports)]
use mappers::*;
pub use mappers::{BlobStore, derive_blob_key};
pub use store::DeidStorageStats;
pub use store::StorageHealth;
mod archive;
pub use archive::recover_storage_backup_from_offline_copy;
pub use archive::{create_storage_backup, restore_storage_backup, verify_storage_backup};
pub use archive::{
    migrate_storage_encryption_from_offline_copy, restore_storage_encryption_migration,
    run_storage_encryption_switch, storage_encryption_switch_pending,
};
