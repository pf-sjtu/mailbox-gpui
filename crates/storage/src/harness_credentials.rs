//! 应用测试和采集构建共用进程内凭据库。采集进程必须先通过资料目录校验。

use mailbox_core::{AppError, AppResult, CredentialTarget, SecretStore};
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct MemorySecrets {
    values: Mutex<HashMap<String, String>>,
    exclusive: Mutex<()>,
    operations: AtomicUsize,
}

static SECRETS: OnceLock<MemorySecrets> = OnceLock::new();
thread_local! {
    static EXCLUSIVE_HELD: Cell<bool> = const { Cell::new(false) };
}

struct ExclusiveScope<'a>(&'a Cell<bool>);

impl Drop for ExclusiveScope<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// 应用测试及采集构建使用的进程内凭据后端。
pub struct AppSecretStore;

#[cfg(feature = "ui-harness")]
impl AppSecretStore {
    /// 在校验专用资料目录后安装空的进程内凭据库。
    ///
    /// # Errors
    /// 当前进程已安装时返回错误。
    pub fn install() -> AppResult<()> {
        SECRETS
            .set(MemorySecrets::default())
            .map_err(|_| unavailable())
    }

    /// 已完成的内存凭据操作数。采集回执只记录计数。
    #[must_use]
    pub fn operation_count() -> usize {
        SECRETS
            .get()
            .map_or(0, |secrets| secrets.operations.load(Ordering::Relaxed))
    }
}

fn unavailable() -> AppError {
    AppError::validation(
        "UI_HARNESS_CREDENTIALS_UNAVAILABLE",
        "采集进程的内存凭据库不可用",
    )
}

fn with_values<T>(operation: impl FnOnce(&mut HashMap<String, String>) -> T) -> AppResult<T> {
    with_store(|secrets| {
        let mut values = secrets.values.lock().map_err(|_| unavailable())?;
        let result = operation(&mut values);
        secrets.operations.fetch_add(1, Ordering::Relaxed);
        Ok(result)
    })
}

fn with_store<T>(operation: impl FnOnce(&MemorySecrets) -> AppResult<T>) -> AppResult<T> {
    #[cfg(feature = "ui-harness")]
    let secrets = SECRETS.get().ok_or_else(unavailable)?;
    #[cfg(not(feature = "ui-harness"))]
    let secrets = SECRETS.get_or_init(MemorySecrets::default);
    EXCLUSIVE_HELD.with(|held| {
        if held.get() {
            return operation(secrets);
        }
        let _lock = secrets.exclusive.lock().map_err(|_| unavailable())?;
        held.set(true);
        let _scope = ExclusiveScope(held);
        operation(secrets)
    })
}

impl SecretStore for AppSecretStore {
    fn set_secret(&self, target: &CredentialTarget, secret: &str) -> AppResult<()> {
        with_values(|values| {
            values.insert(target.canonical_name(), secret.to_owned());
        })
    }

    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>> {
        with_values(|values| values.get(&target.canonical_name()).cloned())
    }

    fn delete_secret(&self, target: &CredentialTarget) -> AppResult<bool> {
        with_values(|values| values.remove(&target.canonical_name()).is_some())
    }

    fn with_exclusive<T>(&self, operation: impl FnOnce() -> T) -> AppResult<T> {
        with_store(|_| Ok(operation()))
    }
}
