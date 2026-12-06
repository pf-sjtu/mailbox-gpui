//! v54 迁移释放的页由现有存储维护轮次收回。

use crate::{AppError, AppResult, MailboxStore, storage_error};
use rusqlite::{Connection, ErrorCode, OptionalExtension as _};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

mod vacuum;

#[cfg(test)]
#[path = "database_space_tests.rs"]
mod tests;

#[cfg(all(test, feature = "sqlcipher"))]
#[path = "database_space_disk_tests.rs"]
mod disk_tests;

const KIND: &str = "search_v54_reclaim";

pub(super) fn schedule(conn: &Connection) -> AppResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO startup_repair_progress(kind,cursor,completed) VALUES (?1,'',0)",
        [KIND],
    )
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

/// 一轮数据库空间维护的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum DatabaseSpaceOutcome {
    /// 无待回收任务或可回收页。
    Unchanged,
    /// 遇到读写活动、应用锁或另一轮维护，稍后重试。
    Busy,
    /// 空间不足，保留原库和待办标记。
    InsufficientSpace {
        /// 保守估计的所需字节数。
        required_bytes: u64,
        /// 所查文件系统中最少的可用字节数。
        available_bytes: u64,
    },
    /// 全量整理完成，且已截断 WAL。
    Reclaimed {
        /// 本轮 VACUUM 的耗时。仅补做 WAL 截断时为空。
        vacuum_elapsed: Option<Duration>,
    },
    /// 完成一批常规增量回收。
    Incremental,
}

impl MailboxStore {
    /// 在独占的维护连接上执行一轮空间维护。取消回调不得访问此连接。
    ///
    /// # Errors
    ///
    /// 读取空间、SQLite 维护或还原连接设置失败时返回错误。
    pub fn maintain_database_space(
        &self,
        database_path: &Path,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> AppResult<DatabaseSpaceOutcome> {
        self.maintain_space_with(database_path, cancelled, || {
            // 临时库和原库 WAL 都位于数据库卷。
            fs4::available_space(database_directory(database_path)).map_err(|error| {
                AppError::Storage {
                    code: "DATABASE_SPACE_QUERY_FAILED".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                }
            })
        })
    }

    fn maintain_space_with(
        &self,
        path: &Path,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
        available_space: impl Fn() -> AppResult<u64>,
    ) -> AppResult<DatabaseSpaceOutcome> {
        use DatabaseSpaceOutcome as Outcome;
        if cancelled() {
            return Ok(Outcome::Busy);
        }
        let timeout = pragma_u64(&self.conn, "busy_timeout")?;
        self.conn
            .busy_timeout(Duration::ZERO)
            .map_err(|error| storage_error(&error))?;
        let result = self.run_space_maintenance(path, cancelled, available_space);
        self.conn
            .busy_timeout(Duration::from_millis(timeout))
            .map_err(|error| storage_error(&error))?;
        result
    }

    fn run_space_maintenance(
        &self,
        path: &Path,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
        available_space: impl Fn() -> AppResult<u64>,
    ) -> AppResult<DatabaseSpaceOutcome> {
        use DatabaseSpaceOutcome as Outcome;
        let conn = &self.conn;
        let mode = pragma_u64(conn, "auto_vacuum")?;
        let task = query_task(conn)?;
        let cancelled = Arc::new(cancelled);
        let Some(cursor) = task else {
            return if mode == 2 && needs_incremental(conn, path)? {
                self.incremental_vacuum(&cancelled)
            } else {
                Ok(Outcome::Unchanged)
            };
        };
        let mut vacuum_elapsed = None;
        if cursor != "checkpoint" {
            if let Some(deferred) = insufficient_space(conn, available_space())? {
                return Ok(deferred);
            }
            if cancelled() || !self.wal_checkpoint_truncate()?.completed() || cancelled() {
                return Ok(Outcome::Busy);
            }
            if cursor.is_empty() {
                let cancel_optimize = cancelled.clone();
                let optimized = self.with_read_cancellation(
                    move || cancel_optimize(),
                    |_| {
                        let tx = conn.unchecked_transaction()?;
                        tx.execute(
                            "INSERT INTO search_index(search_index) VALUES('optimize')",
                            [],
                        )?;
                        set_stage(&tx, "vacuum")?;
                        tx.commit()
                    },
                )?;
                if let Err(error) = optimized {
                    return sql_outcome(&error);
                }
                if cancelled() || !self.wal_checkpoint_truncate()?.completed() || cancelled() {
                    return Ok(Outcome::Busy);
                }
                if let Some(deferred) = insufficient_space(conn, available_space())? {
                    return Ok(deferred);
                }
            }
            let started = Instant::now();
            let cancel_vacuum = cancelled.clone();
            if let Err(error) = self.vacuum(path, mode, move || cancel_vacuum())? {
                return sql_outcome(&error);
            }
            vacuum_elapsed = Some(started.elapsed());
            if pragma_u64(conn, "auto_vacuum")? != if mode == 0 { 2 } else { mode } {
                return Err(AppError::validation(
                    "DATABASE_VACUUM_MODE",
                    "未能更新或保留数据库回收模式",
                ));
            }
            if let Err(error) = set_stage(conn, "checkpoint") {
                return sql_outcome(&error);
            }
        } else if file_has_untruncated_pages(conn, path)? && !cancelled() {
            retry_file_truncation(conn)?;
        }
        if cancelled()
            || !self.wal_checkpoint_truncate()?.completed()
            || file_has_untruncated_pages(conn, path)?
        {
            return Ok(Outcome::Busy);
        }
        conn.execute(
            "UPDATE startup_repair_progress SET completed=1 WHERE kind=?1",
            [KIND],
        )
        .map_or_else(
            |error| sql_outcome(&error),
            |_| Ok(Outcome::Reclaimed { vacuum_elapsed }),
        )
    }

    fn incremental_vacuum(
        &self,
        cancelled: &Arc<impl Fn() -> bool + Send + Sync + 'static>,
    ) -> AppResult<DatabaseSpaceOutcome> {
        if cancelled() {
            return Ok(DatabaseSpaceOutcome::Busy);
        }
        let conn = &self.conn;
        if pragma_u64(conn, "freelist_count")? == 0 {
            retry_file_truncation(conn)?;
        } else {
            let check = cancelled.clone();
            let incremental = self.with_read_cancellation(
                move || check(),
                |_| {
                    let mut statement = conn.prepare("PRAGMA incremental_vacuum(256)")?;
                    let mut rows = statement.query([])?;
                    while rows.next()?.is_some() {}
                    Ok(())
                },
            )?;
            if let Err(error) = incremental {
                return sql_outcome(&error);
            }
        }
        if !cancelled() {
            self.wal_checkpoint_truncate()?;
        }
        Ok(DatabaseSpaceOutcome::Incremental)
    }

    #[cfg(windows)]
    pub(crate) fn needs_database_space_work(&self, path: &Path) -> AppResult<bool> {
        Ok(query_task(&self.conn)?.is_some()
            || (pragma_u64(&self.conn, "auto_vacuum")? == 2
                && needs_incremental(&self.conn, path)?))
    }

    #[cfg(windows)]
    pub(crate) fn release_database_mapping(&self) -> AppResult<()> {
        let conn = &self.conn;
        let limit: Option<u64> = conn
            .pragma_query_value(None, "mmap_size", |row| row.get(0))
            .optional()
            .map_err(|error| storage_error(&error))?;
        if let Some(limit) = limit.filter(|limit| *limit > 0) {
            // 释放当前 Windows 映射。原限额只会在下一次访问文件时重新映射。
            conn.pragma_update(None, "mmap_size", 0)
                .and_then(|()| conn.pragma_update(None, "mmap_size", limit))
                .map_err(|error| storage_error(&error))?;
        }
        Ok(())
    }
}

fn database_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn needs_incremental(conn: &Connection, path: &Path) -> AppResult<bool> {
    Ok(pragma_u64(conn, "freelist_count")? > 0 || file_has_untruncated_pages(conn, path)?)
}

fn file_has_untruncated_pages(conn: &Connection, path: &Path) -> AppResult<bool> {
    let logical = pragma_u64(conn, "page_count")?.saturating_mul(pragma_u64(conn, "page_size")?);
    let physical = std::fs::metadata(path)
        .map_err(|error| AppError::Storage {
            code: "DATABASE_SIZE_QUERY_FAILED".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?
        .len();
    Ok(physical > logical)
}

fn retry_file_truncation(conn: &Connection) -> AppResult<()> {
    // WAL 已空而主库仍被映射时，写一帧令下轮 checkpoint 重新尝试物理截断。
    let user_version: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|error| storage_error(&error))?;
    conn.pragma_update(None, "user_version", user_version)
        .map_err(|error| storage_error(&error))
}

fn insufficient_space(
    conn: &Connection,
    available: AppResult<u64>,
) -> AppResult<Option<DatabaseSpaceOutcome>> {
    let required_bytes = pragma_u64(conn, "page_count")?
        .saturating_mul(pragma_u64(conn, "page_size")?)
        .saturating_mul(2);
    let available_bytes = available?;
    Ok(
        (available_bytes < required_bytes).then_some(DatabaseSpaceOutcome::InsufficientSpace {
            required_bytes,
            available_bytes,
        }),
    )
}

fn set_stage(conn: &Connection, stage: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE startup_repair_progress SET cursor=?2 WHERE kind=?1",
        (KIND, stage),
    )?;
    Ok(())
}

fn pragma_u64(conn: &Connection, name: &str) -> AppResult<u64> {
    use rusqlite::types::{Type, ValueRef};
    conn.pragma_query_value(None, name, |row| {
        // SQLCipher 的 page_size 由 cipher_page_size 处理，数值以文本返回。
        if let ValueRef::Text(bytes) = row.get_ref(0)? {
            let text = std::str::from_utf8(bytes).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
            })?;
            return text.parse().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
            });
        }
        row.get(0)
    })
    .map_err(|error| storage_error(&error))
}

fn query_task(conn: &Connection) -> AppResult<Option<String>> {
    let current: Option<(String, bool)> = conn
        .query_row(
            "SELECT cursor,completed FROM startup_repair_progress WHERE kind=?1",
            [KIND],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|error| storage_error(&error))?;
    if let Some((cursor, completed)) = current {
        return Ok((!completed).then_some(cursor));
    }
    // 已运行过早期 v54 的库可能已清理旧表，但没有回收标记。
    let upgraded: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM startup_repair_progress
         WHERE kind=?1 AND completed=1)",
            [super::search_position_repair::KIND],
            |row| row.get(0),
        )
        .map_err(|error| storage_error(&error))?;
    if upgraded {
        schedule(conn)?;
    }
    Ok(upgraded.then(String::new))
}

fn sql_outcome(error: &rusqlite::Error) -> AppResult<DatabaseSpaceOutcome> {
    match error.sqlite_error_code() {
        Some(
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked | ErrorCode::OperationInterrupted,
        ) => Ok(DatabaseSpaceOutcome::Busy),
        _ => Err(storage_error(error)),
    }
}
