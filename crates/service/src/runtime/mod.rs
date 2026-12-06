#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

pub use jobs_queue::{runtime_cancel, runtime_snapshot, runtime_sync_submit};
pub use locks::InstanceLockGuard;
pub use network::runtime_network_restored;
pub use sync_coverage::{SyncConnection, SyncCoverage, SyncFolderScope};
pub use types::{CancelRequest, RunSnapshot, RuntimeSnapshot};
pub use worker_telemetry::{Totals as WorkerTotals, Worker, WorkerActivity};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use crate::platform::AppHost;
#[allow(unused_imports)]
pub(crate) use crate::sync_commands::{AccountSyncReportDto, AccountSyncRequestDto};
#[allow(unused_imports)]
pub(crate) use chrono::Timelike;
#[allow(unused_imports)]
pub(crate) use mailbox_core::{AppConfig, AppError, AppPaths, ProtocolKind, SpecialUse};
#[allow(unused_imports)]
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[allow(unused_imports)]
pub(crate) use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
#[allow(unused_imports)]
pub(crate) use uuid::Uuid;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_idle;

mod diagnostics;
#[allow(unused_imports)]
pub(crate) use diagnostics::*;
pub(crate) mod idle;
#[allow(unused_imports)]
pub(crate) use idle::*;
mod jobs_due;
#[allow(unused_imports)]
pub(crate) use jobs_due::*;
mod jobs_queue;
#[allow(unused_imports)]
pub(crate) use jobs_queue::*;
mod jobs_run;
#[allow(unused_imports)]
pub(crate) use jobs_run::*;
mod jobs_status;
#[allow(unused_imports)]
pub(crate) use jobs_status::*;
mod locks;
#[allow(unused_imports)]
pub(crate) use locks::*;
mod loops;
#[allow(unused_imports)]
pub(crate) use loops::*;
mod network;
mod sync_coverage;
#[allow(unused_imports)]
pub(crate) use network::*;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub(crate) mod worker_telemetry;

/// 原生观察模式允许只读收信与通知观察，暂停写回和维护 worker。
pub(crate) fn is_observation_mode() -> bool {
    std::env::args_os().any(|arg| arg == "--observe-runtime")
}
