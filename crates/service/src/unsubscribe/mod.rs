#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::needless_pass_by_value)]

pub use commands::{
    unsubscribe_exclude_keywords_get, unsubscribe_exclude_keywords_set, unsubscribe_scan,
    unsubscribe_scan_cancel, unsubscribe_scan_latest, unsubscribe_scan_start,
    unsubscribe_scan_status,
};
pub use dto::{
    UnsubscribeExcludeKeywordsDto, UnsubscribeExcludeKeywordsSetDto, UnsubscribeItemDto,
    UnsubscribeScanResultDto, UnsubscribeScanStartDto, UnsubscribeScanStatusDto,
    UnsubscribeScanStatusRequestDto,
};
pub use jobs::UnsubJobStatus;

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use mailbox_core::{
    LlmChatMessage, LlmChatRequest, LlmClientConfig, LlmRole, unsubscribe_submit_tool,
};
#[allow(unused_imports)]
pub(crate) use std::fmt::Write;
#[allow(unused_imports)]
pub(crate) use std::sync::{Mutex, OnceLock};

mod commands;
#[allow(unused_imports)]
pub(crate) use commands::*;
mod dto;
#[allow(unused_imports)]
pub(crate) use dto::*;
mod extract;
#[allow(unused_imports)]
pub(crate) use extract::*;
mod jobs;
#[allow(unused_imports)]
pub(crate) use jobs::*;
mod scan;
#[allow(unused_imports)]
pub(crate) use scan::*;
#[cfg(test)]
mod tests;
