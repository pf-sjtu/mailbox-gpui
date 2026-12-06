#![allow(clippy::wildcard_imports)]
//! 本地脱敏服务（deid-server）的客户端与占位符原语。
//!
//! 契约见 `openspec/changes/ai-deid-gateway`：`DeidClient` 只打回环 HTTP 服务，
//! `placeholder` 负责 `[[KIND_n]]` 占位符的归一化、渲染、替换与还原。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{AppError, AppResult};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::time::Duration;

mod client;
#[allow(unused_imports)]
pub(crate) use client::*;
pub use client::{DEID_PROTOCOL_MAJOR, DeidClient, DeidDetectResponse, DeidEntity, DeidHealth};
pub mod placeholder;
pub use placeholder::{DeidSpan, RedactOutcome, apply_spans, normalize, render, restore};
mod client_tests;
mod placeholder_tests;
