#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

pub use scheduled::{
    ComposeSendUndoableRequestDto, ComposeUndoableSendDto, compose_send_with_undo,
};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
mod draft_queue;
#[allow(unused_imports)]
pub(crate) use draft_queue::*;
mod draft_snapshot;
#[allow(unused_imports)]
pub(crate) use draft_snapshot::*;
mod ews;
#[allow(unused_imports)]
pub(crate) use ews::*;
mod scheduled;
#[allow(unused_imports)]
pub(crate) use scheduled::*;
mod sent;
#[allow(unused_imports)]
pub(crate) use sent::*;
mod smtp;
#[allow(unused_imports)]
pub(crate) use smtp::*;
mod tempmail_send;
#[allow(unused_imports)]
pub(crate) use tempmail_send::*;
mod validate;
#[allow(unused_imports)]
pub(crate) use validate::*;
