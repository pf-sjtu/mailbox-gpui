//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::wildcard_imports)]

pub use commands::{
    CalendarInvitePreviewRequest, calendar_event_delete, calendar_event_list,
    calendar_event_upsert, calendar_invite_handle, calendar_invite_preview,
    calendar_reminder_mark_triggered, calendar_reminders_due, calendar_sync_conflict_list,
    calendar_sync_conflict_record, calendar_sync_conflict_resolve, calendar_sync_operation_enqueue,
    calendar_sync_operation_list, calendar_sync_operation_mark_done, calendar_sync_state_get,
    calendar_sync_state_upsert,
};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use crate::*;
#[allow(unused_imports)]
pub(crate) use mailbox_core::AppPaths;
pub(crate) use mailbox_core::{
    CalendarEvent, CalendarInviteResponse, CalendarInviteResult, CalendarReminder,
    CalendarReminderMethod, CalendarSyncConflict, CalendarSyncOperation, CalendarSyncOperationKind,
    CalendarSyncOperationStatus, CalendarSyncProviderKind, CalendarSyncState,
};
#[allow(unused_imports)]
pub(crate) use uuid::Uuid;

mod commands;
#[allow(unused_imports)]
pub(crate) use commands::*;
mod dto_impl;
#[allow(unused_imports)]
pub(crate) use dto_impl::*;
mod parse;
#[allow(unused_imports)]
pub(crate) use parse::*;
