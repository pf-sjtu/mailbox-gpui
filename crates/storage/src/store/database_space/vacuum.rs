use super::{
    AppError, AppResult, MailboxStore, Path, database_directory, pragma_u64, storage_error,
};
use rusqlite::limits::Limit;
use tempfile::TempDir;

const CACHE_SIZE_KIB: i64 = -8192;

impl MailboxStore {
    pub(super) fn vacuum(
        &self,
        path: &Path,
        mode: u64,
        cancelled: impl Fn() -> bool + Send + 'static,
    ) -> AppResult<rusqlite::Result<()>> {
        let conn = &self.conn;
        let (vacuum_temp_store, scratch) = if self.has_cipher_key {
            ("MEMORY", None)
        } else {
            let scratch = tempfile::Builder::new()
                .prefix(".mailbox-vacuum-")
                .tempdir_in(database_directory(path))
                .map_err(|error| scratch_error(&error))?;
            ("FILE", Some(scratch))
        };
        let temp_store = pragma_u64(conn, "temp_store")?;
        let cache_size: i64 = conn
            .pragma_query_value(None, "cache_size", |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        // 文件路由作用于当前线程，整理期间不启动 SQLite 排序线程。
        let worker_limit = conn
            .set_limit(Limit::SQLITE_LIMIT_WORKER_THREADS, 0)
            .map_err(|error| storage_error(&error))?;
        let result = self.with_read_cancellation(cancelled, |_| {
            conn.pragma_update(None, "temp_store", vacuum_temp_store)?;
            conn.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;
            if mode == 0 {
                conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
            }
            mailbox_sqlite_vacuum::vacuum(conn, scratch.as_ref().map(TempDir::path))
        });

        let restore_temp = conn.pragma_update(None, "temp_store", temp_store);
        let restore_cache = conn.pragma_update(None, "cache_size", cache_size);
        let restore_workers = conn.set_limit(Limit::SQLITE_LIMIT_WORKER_THREADS, worker_limit);
        let cleanup = scratch.map_or(Ok(()), TempDir::close);
        restore_temp
            .and(restore_cache)
            .and(restore_workers)
            .map_err(|error| storage_error(&error))?;
        cleanup.map_err(|error| scratch_error(&error))?;
        result
    }
}

fn scratch_error(error: &std::io::Error) -> AppError {
    AppError::Storage {
        code: "DATABASE_VACUUM_TEMP_DIR".to_owned(),
        message: error.to_string(),
        retryable: true,
    }
}
