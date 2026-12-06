#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

pub use db::{database_encryption_set, database_encryption_status};
pub use lock::{
    app_lock_lock, app_lock_record_activity, app_lock_set, app_lock_status, app_lock_unlock,
};
pub use manifest::app_bridge_manifest;
pub use misc_cmds::{
    get_app_config, layout_preference_get, layout_preference_set, open_external_url,
    settings_last_saved_get, settings_touch, theme_preference_get, theme_preference_set,
};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use {app_lock::*, database::*, llm::*};

// system 子模块（helper 按子领域拆分，命令留在本文件）
mod app_lock;
mod database;
mod llm;

mod db;
mod search_positions;
#[allow(unused_imports)]
pub(crate) use db::*;
pub(crate) use search_positions::repair_damaged_search_documents;
mod jev;
#[allow(unused_imports)]
pub(crate) use jev::*;
mod manifest;
#[allow(unused_imports)]
pub(crate) use manifest::*;
mod lock;
#[allow(unused_imports)]
pub(crate) use lock::*;
mod misc_cmds;
#[allow(unused_imports)]
pub(crate) use misc_cmds::*;
