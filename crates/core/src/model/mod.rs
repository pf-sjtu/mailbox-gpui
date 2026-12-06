#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{MailServerPreset, ResolvedMailProviderConfig};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use uuid::Uuid;

mod account;
#[allow(unused_imports)]
pub(crate) use account::*;
pub use account::{
    Account, AccountProxyConfig, AccountServerConfig, AccountStatus, AuthType, CredentialKind,
    Identity, MailTemplate, ProtocolKind, ProxyKind, ReadReceiptResponsePolicy, Signature,
};
mod calendar;
#[allow(unused_imports)]
pub(crate) use calendar::*;
pub use calendar::{
    CalendarEvent, CalendarInviteResponse, CalendarInviteResult, CalendarReminder,
    CalendarReminderMethod, CalendarSyncConflict, CalendarSyncOperation, CalendarSyncOperationKind,
    CalendarSyncOperationStatus, CalendarSyncProviderKind, CalendarSyncState,
};
mod contact;
#[allow(unused_imports)]
pub(crate) use contact::*;
pub use contact::{
    Contact, ContactAutocompleteSuggestion, ContactEmail, ContactEmailKind, ContactGroup,
    ContactGroupExpansion, ContactGroupMember, ContactImportResult, ContactPhone, ContactPhoneKind,
    ContactRecord, ContactSource,
};
mod crypto;
#[allow(unused_imports)]
pub(crate) use crypto::*;
pub use crypto::{CryptoKeyKind, CryptoKeyRecord, CryptoTrustLevel};
mod folder;
#[allow(unused_imports)]
pub(crate) use folder::*;
pub use folder::{Folder, FolderLocalMeta, FolderQuota, FolderSyncScope, SpecialUse};
mod ids;
#[allow(unused_imports)]
pub(crate) use ids::*;
pub use ids::{
    AccountId, CalendarEventId, CalendarReminderId, CalendarSyncConflictId,
    CalendarSyncOperationId, ContactEmailId, ContactGroupId, ContactId, ContactPhoneId,
    CryptoKeyId, EmailAddress, FolderId, IdentityId, MailTemplateId, MessageId, OutboxOperationId,
    SavedSearchId, ScheduledSendId, SignatureId, TaskId, TempMailAddressId, ThreadId,
};
mod message;
#[allow(unused_imports)]
pub(crate) use message::*;
pub use message::{
    ImapFolderState, ImapMessageUid, JmapAccountState, JmapMessageMapping, MessageEnvelope,
    SavedSearch, TempMailLocalAddress, ThreadSummary, ThreadingMode, compute_thread_id,
    normalize_thread_subject,
};
mod notification;
#[allow(unused_imports)]
pub(crate) use notification::*;
pub use notification::{
    DoNotDisturbSchedule, NewMailNotification, NewMailNotificationDecision, NewMailToastSummary,
    NotificationMode, NotificationPreference, NotificationPriority,
};
mod outbox;
#[allow(unused_imports)]
pub(crate) use outbox::*;
pub use outbox::{
    OutboxOperation, OutboxOperationKind, OutboxOperationStatus, ScheduledSend, ScheduledSendStatus,
};
mod task;
#[allow(unused_imports)]
pub(crate) use task::*;
pub use task::{TaskItem, TaskPriority, TaskStatus};
mod tests;
#[allow(unused_imports)]
pub(crate) use tests::*;
