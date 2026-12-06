#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

pub use compose::{ComposeSendUndoableRequestDto, ComposeUndoableSendDto, compose_send_with_undo};
pub use compose_cmds::{
    CancelledOutboxAttachmentDto, CancelledOutboxDraftDto, ComposeVerificationDecision,
    RestoredAttachmentPayload, compose_ack_send_receipt, compose_bulk_single_plan,
    compose_cancel_scheduled, compose_list_scheduled, compose_outbox_cancelled_draft,
    compose_outbox_list, compose_outbox_reschedule, compose_outbox_resolve, compose_save_draft,
    compose_schedule, compose_send,
};
pub use compose_resume::ResumedDraftDto;
pub use empty_folder::{
    EmptyFolderOutcome, EmptyFolderPlan, messages_empty_folder, messages_prepare_empty_folder,
};
pub use list::{
    message_list_folder, message_list_page, message_list_thread, message_list_unified_inbox,
    search_query,
};
pub use ops::{
    MessageSetCategoryDto, MessageSetCategoryRequestDto, MessageSnoozeDto, MessageSnoozeRequestDto,
    message_batch, message_copy, message_labels_get, message_move, message_set_category,
    message_snooze, message_update_flags,
};
pub use read::{MarkAllReadRequestDto, MarkAllReadResultDto, messages_mark_all_read};
pub use recall_cmds::{message_recall, message_recall_capability};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use {batch::*, compose::*, recall::*, search::*};

// message 子模块（helper 按子领域拆分，命令留在本文件）
mod batch;
mod compose;
mod recall;
mod search;

pub mod compose_attachment;
mod compose_cmds;
mod compose_resume;
#[allow(unused_imports)]
pub(crate) use compose_cmds::*;
pub use compose_resume::compose_resume_draft;
pub mod labels;
mod list;
mod snooze;
#[allow(unused_imports)]
pub(crate) use list::*;
pub use list::{message_list_window, search_query_window, search_query_window_with_coverage};
pub(crate) use snooze::{spawn_snooze_worker, wake_snooze_worker};
mod ops;
mod outbox_controls;
#[allow(unused_imports)]
pub(crate) use ops::*;
pub use outbox_controls::{
    OutboxControl, OutboxDraftPreview, active_outbox_list, control_sync_outbox,
    outbox_draft_previews, outbox_indexed_recipients,
};
mod empty_folder;
mod read;
#[allow(unused_imports)]
pub(crate) use read::*;
mod recall_cmds;
#[allow(unused_imports)]
pub(crate) use recall_cmds::*;
