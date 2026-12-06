//! `crates/service` 单元测试（从 main.rs 内联 mod tests 抽出，降低单文件体量）。
#![allow(dead_code, clippy::wildcard_imports)]

#[allow(clippy::wildcard_imports)]
use super::*;
use mailbox_backends::EwsAuth;
#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;

mod support;
pub(crate) use support::*;
#[cfg(feature = "pop3-loopback-fixture")]
#[path = "../../tests/service_flows/b5c_imap/fixture.rs"]
pub(crate) mod b5c_imaps;
mod batch_a;
mod batch_b;
mod draft_a;
mod draft_b;
mod dto_a;
mod dto_b;
mod dto_c;
mod dto_d;
mod folder_tests;
mod jev_real;
mod move_a;
mod move_b;
mod organize_edge;
mod outbox_a;
mod outbox_b;
mod prod_a;
mod prod_b;
mod prod_c;
#[path = "../../tests/service_flows/profile.rs"]
pub(crate) mod profile;
mod real_copy_search;
mod scheduled;
mod scheduled_deferred;
mod triage;
