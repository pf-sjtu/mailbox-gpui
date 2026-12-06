#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{AppError, AppResult};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::{
    collections::HashMap,
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

mod ai_triage;
pub use ai_triage::AiTriageConfig;
#[allow(unused_imports)]
pub(crate) use ai_triage::*;
mod app_config;
#[allow(unused_imports)]
pub(crate) use app_config::*;
pub use app_config::{
    AccountPolicy, AppConfig, AppLockConfig, DatabaseEncryptionConfig, LlmConfig, OAuthConfig,
    TempMailConfig,
};
mod deid;
pub use deid::DeidConfig;
#[allow(unused_imports)]
pub(crate) use deid::*;
mod jev;
#[allow(unused_imports)]
pub(crate) use jev::*;
pub use jev::{
    JEV_ALTERNATE_BASE_URL, JEV_ALTERNATE_MODEL, JEV_DEFAULT_BASE_URL, JEV_DEFAULT_MODEL, JevConfig,
};
mod io;
#[allow(unused_imports)]
pub(crate) use io::*;
mod prefs;
#[allow(unused_imports)]
pub(crate) use prefs::*;
pub use prefs::{
    LayoutPreferenceDto, NotificationSettings, StoragePolicyConfig, SyncPreferences,
    ThemePreferenceDto, UnsubscribeConfig,
};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{APP_NAME, AppPaths};
