use crate::{AppResult, MailboxStore, storage_error};
use rusqlite::Connection;

const CANCEL_CHECK_VM_STEPS: i32 = 4096;

struct ClearProgressHandler<'a>(&'a Connection);

impl Drop for ClearProgressHandler<'_> {
    fn drop(&mut self) {
        // 成功安装后，借用持有期间该连接始终归 MailboxStore 所有。
        let _ = self.0.progress_handler(0, None::<fn() -> bool>);
    }
}

impl MailboxStore {
    /// 在独占的只读连接上执行查询。回调不得调用同一 `SQLite` 连接。
    ///
    /// # Errors
    ///
    /// 当连接无法安装进度回调时返回错误。
    pub fn with_read_cancellation<R>(
        &self,
        is_cancelled: impl FnMut() -> bool + Send + 'static,
        operation: impl FnOnce(&Self) -> R,
    ) -> AppResult<R> {
        self.conn
            .progress_handler(CANCEL_CHECK_VM_STEPS, Some(is_cancelled))
            .map_err(|error| storage_error(&error))?;
        let _handler = ClearProgressHandler(&self.conn);
        Ok(operation(self))
    }
}

#[cfg(test)]
mod tests {
    use super::{Connection, MailboxStore};
    use rusqlite::ErrorCode;

    const QUERY: &str = "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<20000) SELECT sum(i) FROM n";

    #[test]
    fn interrupts_sql_and_clears_the_handler_before_the_next_read() {
        let store = MailboxStore::from_connection(Connection::open_in_memory().unwrap());
        let read =
            |store: &MailboxStore| store.conn.query_row(QUERY, [], |row| row.get::<_, i64>(0));
        let mut steps = 0;
        let interrupted = store
            .with_read_cancellation(
                move || {
                    steps += 1;
                    steps >= 3
                },
                read,
            )
            .unwrap();
        assert_eq!(
            interrupted.unwrap_err().sqlite_error_code(),
            Some(ErrorCode::OperationInterrupted)
        );
        assert_eq!(read(&store).unwrap(), 200_010_000);
    }
}
