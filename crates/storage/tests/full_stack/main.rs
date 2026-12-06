#![allow(clippy::wildcard_imports)]
//! 全栈集成测试：真实后端 + `SQLite数据库`
//!
//! 测试直接调用 Rust 后端代码，使用真实的 `SQLite` 数据库。
//! 不依赖浏览器或 WebDriver，测试更可靠、更快。

use std::time::Duration;
use uuid::Uuid;

mod part1;
mod part2;
