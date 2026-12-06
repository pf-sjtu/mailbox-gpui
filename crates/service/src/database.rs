//! 应用数据库服务唯一入口；运行期复用一个写连接和两个只读连接。
use mailbox_core::{AppError, AppPaths, AppResult};
use mailbox_storage::DbService;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static DATABASE: OnceLock<DbService> = OnceLock::new();
static OPEN_FAILURE: Mutex<Option<(Instant, AppError)>> = Mutex::new(None);
const OPEN_RETRY_DELAY: Duration = Duration::from_secs(2);

pub(crate) fn service() -> AppResult<&'static DbService> {
    if let Some(service) = DATABASE.get() {
        return Ok(service);
    }
    let mut failure = OPEN_FAILURE
        .lock()
        .map_err(|_| AppError::validation("DATABASE_OPEN_STATE_LOST", "数据库打开状态不可用"))?;
    if let Some(service) = DATABASE.get() {
        return Ok(service);
    }
    if let Some((when, error)) = failure.as_ref()
        && when.elapsed() < OPEN_RETRY_DELAY
    {
        return Err(error.clone());
    }
    match AppPaths::default_paths().and_then(|paths| DbService::open_app(&paths)) {
        Ok(database) => {
            *failure = None;
            Ok(DATABASE.get_or_init(|| database))
        }
        Err(error) => {
            *failure = Some((Instant::now(), error.clone()));
            Err(error)
        }
    }
}
