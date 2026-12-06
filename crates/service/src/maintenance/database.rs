use mailbox_core::AppPaths;
use mailbox_storage::{DatabaseSpaceOutcome, MailboxStore};

/// 返回是否仍需维护。由现有存储维护循环安排下一轮。
pub(super) fn run_round() -> bool {
    if crate::app_lock_blocks_background_work() {
        return false;
    }
    match maintain() {
        Ok(pending) => pending,
        Err(error) => {
            eprintln!("[maintenance] DATABASE_MAINTENANCE_FAILED: {error}");
            true
        }
    }
}

fn maintain() -> Result<bool, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let epoch = crate::model_lock_epoch();
    if epoch.is_none() || crate::app_lock_blocks_background_work() {
        return Ok(false);
    }
    let store = MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?;
    let outcome = db.maintain_space_when_idle(&store, move || crate::model_lock_epoch() != epoch);
    // 即使磁盘空间不足或整理失败，损坏载荷仍可在独立的小事务中修复。
    if db.has_search_damage() {
        crate::system::repair_damaged_search_documents(db, &paths)?;
    }
    match outcome.map_err(|error| error.to_string())? {
        DatabaseSpaceOutcome::InsufficientSpace {
            required_bytes,
            available_bytes,
        } => {
            eprintln!(
                "[maintenance] DATABASE_VACUUM_DEFERRED_SPACE required_bytes={required_bytes} available_bytes={available_bytes}"
            );
            Ok(true)
        }
        DatabaseSpaceOutcome::Reclaimed { vacuum_elapsed } => {
            let vacuum_ms = vacuum_elapsed.map(|elapsed| elapsed.as_millis());
            eprintln!("[maintenance] DATABASE_VACUUM_COMPLETED vacuum_ms={vacuum_ms:?}");
            Ok(db.has_search_damage())
        }
        DatabaseSpaceOutcome::Busy | DatabaseSpaceOutcome::Incremental => Ok(true),
        DatabaseSpaceOutcome::Unchanged => Ok(db.has_search_damage()),
    }
}
