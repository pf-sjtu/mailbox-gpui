#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
mod actions;
#[allow(unused_imports)]
pub(crate) use actions::*;
mod dispatch;
mod executor;
pub(crate) use dispatch::*;
#[allow(unused_imports)]
pub(crate) use executor::*;
mod helpers;
#[allow(unused_imports)]
pub(crate) use helpers::*;
