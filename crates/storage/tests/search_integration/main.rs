#![allow(clippy::wildcard_imports)]
//! 搜索与邮件组织集成测试：覆盖全文搜索、邮件列表查询、分页等
//!
//! 这些测试使用真实 `SQLite` 数据库，验证存储层的搜索和组织功能。

use mailbox_core::{EmailAddress, Folder, MessageEnvelope, SpecialUse};
use mailbox_storage::MailboxStore;
use std::time::{Duration, Instant};
use uuid::Uuid;

mod part1;
mod part2;
