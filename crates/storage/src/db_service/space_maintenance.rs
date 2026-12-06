//! 数据库 worker 与空闲空间维护的协调。
use super::{DbService, MailboxStore, Ordering};
#[cfg(windows)]
use super::{stopped_error, submit_blocking_job};
use crate::DatabaseSpaceOutcome;
use mailbox_core::AppResult;

impl DbService {
    /// 现有维护线程在自己的连接上回收空间。任何新队列活动都会中止本轮。
    pub fn maintain_space_when_idle(
        &self,
        store: &MailboxStore,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> AppResult<DatabaseSpaceOutcome> {
        let Ok(_guard) = self.state.maintenance.try_lock() else {
            return Ok(DatabaseSpaceOutcome::Busy);
        };
        let state = self.state.clone();
        let generation = state.traffic.load(Ordering::Acquire);
        let database_busy = move || {
            state.active.load(Ordering::Acquire) != 0
                || state.traffic.load(Ordering::Acquire) != generation
                || state.stopped.load(Ordering::Acquire)
        };
        let path = self.paths.database_file();
        #[cfg(windows)]
        if !database_busy() && store.needs_database_space_work(&path)? {
            let search = self
                .search_reader
                .lock()
                .map_err(|_| stopped_error())?
                .clone();
            for sender in self
                .readers
                .iter()
                .chain([&self.writer])
                .chain(search.as_ref())
            {
                if database_busy() {
                    return Ok(DatabaseSpaceOutcome::Busy);
                }
                submit_blocking_job(
                    &self.state,
                    sender,
                    MailboxStore::release_database_mapping,
                    None,
                )?;
            }
        }
        store.maintain_database_space(&path, move || database_busy() || cancelled())
    }
}
