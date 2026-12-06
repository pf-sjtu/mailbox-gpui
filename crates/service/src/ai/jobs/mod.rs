#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

#[allow(unused_imports)]
use super::*;

mod exec;
pub(crate) use exec::*;
mod prompts;
pub(crate) use prompts::*;
mod registry;
pub(crate) use registry::*;
mod summary_dispatch;
#[cfg(test)]
mod tests;
