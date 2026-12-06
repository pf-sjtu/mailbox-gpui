//! 专属 `SQLite` worker：一个写连接和两个只读连接，调用方只提交短、无网络的闭包。
#![allow(clippy::missing_errors_doc)]

use crate::{MailboxStore, store::search_damage::SearchDamageQueue};
use mailbox_core::{AppPaths, AppResult};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
};
use tokio::sync::{mpsc, oneshot};

mod space_maintenance;

type Job = Box<dyn FnOnce(&MailboxStore) + Send + 'static>;

/// 进程内可复用 `SQLite` 服务。队列满时发送方等待，避免无限堆积；DB 线程绝不做网络 I/O。
#[derive(Clone)]
pub struct DbService {
    state: Arc<DbServiceState>,
    writer: mpsc::Sender<Job>,
    readers: Arc<[mpsc::Sender<Job>; 2]>,
    search_reader: Arc<std::sync::Mutex<Option<mpsc::Sender<Job>>>>,
    paths: Arc<AppPaths>,
    next_reader: Arc<AtomicUsize>,
}

struct DbServiceState {
    stopped: AtomicBool,
    traffic: AtomicUsize,
    active: AtomicUsize,
    maintenance: std::sync::Mutex<()>,
    search_damage: SearchDamageQueue,
}

impl DbService {
    /// 打开 app 数据库：writer 会执行正常迁移；两个 reader 只读打开且不会迁移。
    pub fn open_app(paths: &AppPaths) -> AppResult<Self> {
        let writer_store = MailboxStore::open_app_database(paths)?;
        let mut reader_one = MailboxStore::open_app_database_read_only(paths)?;
        let mut reader_two = MailboxStore::open_app_database_read_only(paths)?;
        let search_damage = writer_store.search_damage.clone();
        reader_one.search_damage = search_damage.clone();
        reader_two.search_damage = search_damage.clone();
        let writer = spawn_worker(writer_store, "mailbox-db-writer");
        let reader_one = spawn_worker(reader_one, "mailbox-db-reader-1");
        let reader_two = spawn_worker(reader_two, "mailbox-db-reader-2");
        Ok(Self {
            state: Arc::new(DbServiceState {
                stopped: AtomicBool::new(false),
                traffic: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                maintenance: std::sync::Mutex::new(()),
                search_damage,
            }),
            writer,
            readers: Arc::new([reader_one, reader_two]),
            search_reader: Arc::new(std::sync::Mutex::new(None)),
            paths: Arc::new(paths.clone()),
            next_reader: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// 提交短写事务；闭包及返回 DTO 必须 `Send`，并且不得做网络 I/O。
    pub async fn write<R, F>(&self, operation: F) -> AppResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
    {
        submit(&self.state, &self.writer, operation).await
    }

    /// 提交只读查询，轮询两个 reader。连接均以 readonly 模式打开、不运行 migrate。
    pub async fn read<R, F>(&self, operation: F) -> AppResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
    {
        let index = self.next_reader.fetch_add(1, Ordering::Relaxed) % self.readers.len();
        submit(&self.state, &self.readers[index], operation).await
    }

    /// 重型本地搜索独享只读连接和队列，普通邮件列表避免排在 FTS 扫描之后。
    pub async fn read_search<R, F>(&self, operation: F) -> AppResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
    {
        ensure_running(&self.state)?;
        let _opening = Activity::begin(&self.state);
        let sender = {
            let mut reader = self.search_reader.lock().map_err(|_| stopped_error())?;
            if let Some(sender) = reader.as_ref() {
                sender.clone()
            } else {
                let mut store = MailboxStore::open_app_database_read_only(&self.paths)?;
                store.search_damage = self.state.search_damage.clone();
                let sender = spawn_worker(store, "mailbox-db-search");
                *reader = Some(sender.clone());
                sender
            }
        };
        submit(&self.state, &sender, operation).await
    }

    /// 同步命令使用的短写事务接口；不得从 Tokio async worker 内调用。
    pub fn write_blocking<R, F>(&self, operation: F) -> AppResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
    {
        submit_blocking(&self.state, &self.writer, operation)
    }

    /// 同步命令使用的只读接口；reader 连接永不运行 migrate。
    pub fn read_blocking<R, F>(&self, operation: F) -> AppResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
    {
        let index = self.next_reader.fetch_add(1, Ordering::Relaxed) % self.readers.len();
        submit_blocking(&self.state, &self.readers[index], operation)
    }

    /// 使所有后续提交快速失败；现有已入队的短事务可以完成。
    pub fn shutdown(&self) {
        self.state.stopped.store(true, Ordering::Release);
    }

    /// 只读搜索是否发现了待修复的压缩载荷。
    #[must_use]
    pub fn has_search_damage(&self) -> bool {
        self.state.search_damage.has_pending()
    }
}

struct Activity(Arc<DbServiceState>);

impl Activity {
    fn begin(state: &Arc<DbServiceState>) -> Self {
        state.active.fetch_add(1, Ordering::AcqRel);
        state.traffic.fetch_add(1, Ordering::AcqRel);
        Self(state.clone())
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Release);
    }
}

fn spawn_worker(store: MailboxStore, name: &str) -> mpsc::Sender<Job> {
    let (sender, mut receiver) = mpsc::channel::<Job>(128);
    let name = name.to_owned();
    thread::Builder::new()
        .name(name)
        .spawn(move || {
            while let Some(job) = receiver.blocking_recv() {
                job(&store);
            }
        })
        .expect("mailbox db worker thread starts");
    sender
}

async fn submit<R, F>(
    state: &Arc<DbServiceState>,
    sender: &mpsc::Sender<Job>,
    operation: F,
) -> AppResult<R>
where
    R: Send + 'static,
    F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
{
    ensure_running(state)?;
    let (result_sender, result_receiver) = oneshot::channel();
    sender
        .send(job(operation, result_sender, Some(Activity::begin(state))))
        .await
        .map_err(|_| mailbox_core::AppError::Internal {
            code: "DB_SERVICE_STOPPED".to_owned(),
            message: "database worker stopped".to_owned(),
            retryable: true,
        })?;
    result_receiver
        .await
        .map_err(|_| mailbox_core::AppError::Internal {
            code: "DB_SERVICE_STOPPED".to_owned(),
            message: "database worker stopped before returning result".to_owned(),
            retryable: true,
        })?
}

fn submit_blocking<R, F>(
    state: &Arc<DbServiceState>,
    sender: &mpsc::Sender<Job>,
    operation: F,
) -> AppResult<R>
where
    R: Send + 'static,
    F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
{
    submit_blocking_job(state, sender, operation, Some(Activity::begin(state)))
}

fn submit_blocking_job<R, F>(
    state: &DbServiceState,
    sender: &mpsc::Sender<Job>,
    operation: F,
    activity: Option<Activity>,
) -> AppResult<R>
where
    R: Send + 'static,
    F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
{
    ensure_running(state)?;
    let (result_sender, result_receiver) = oneshot::channel();
    sender
        .blocking_send(job(operation, result_sender, activity))
        .map_err(|_| stopped_error())?;
    result_receiver
        .blocking_recv()
        .map_err(|_| stopped_error())?
}

fn job<R, F>(
    operation: F,
    result_sender: oneshot::Sender<AppResult<R>>,
    activity: Option<Activity>,
) -> Job
where
    R: Send + 'static,
    F: FnOnce(&MailboxStore) -> AppResult<R> + Send + 'static,
{
    Box::new(move |store| {
        if result_sender.is_closed() {
            return;
        }
        let result = catch_unwind(AssertUnwindSafe(|| operation(store))).unwrap_or_else(|_| {
            Err(mailbox_core::AppError::Internal {
                code: "DB_SERVICE_JOB_PANIC".to_owned(),
                message: "database worker job panicked".to_owned(),
                retryable: false,
            })
        });
        drop(activity);
        let _ = result_sender.send(result);
    })
}

fn ensure_running(state: &DbServiceState) -> AppResult<()> {
    if state.stopped.load(Ordering::Acquire) {
        Err(stopped_error())
    } else {
        Ok(())
    }
}
fn stopped_error() -> mailbox_core::AppError {
    mailbox_core::AppError::Internal {
        code: "DB_SERVICE_STOPPED".to_owned(),
        message: "database service stopped".to_owned(),
        retryable: true,
    }
}

#[cfg(test)]
mod tests {
    use super::DbService;
    use crate::MailboxStore;
    use crate::OUTBOX_MAX_AUTOMATIC_RETRIES;
    use crate::types::OutboxReconciliationResult;
    use mailbox_core::{
        Account, AccountStatus, AppPaths, AuthType, OutboxOperation, OutboxOperationKind,
        OutboxOperationStatus, ProtocolKind,
    };
    use uuid::Uuid;

    #[test]
    fn db_service_read_write_and_prepared_cache_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_config_dir(dir.path());
        let service = DbService::open_app(&paths).expect("open_app");

        let mmap_write: i64 = service
            .write_blocking(|store| {
                store
                    .conn
                    .pragma_query_value(None, "mmap_size", |row| row.get(0))
                    .map_err(|e| crate::storage_error(&e))
            })
            .expect("query write mmap");
        assert!(mmap_write >= 0);

        let ro_err = service.read_blocking(|store| {
            store
                .conn
                .execute("CREATE TABLE IF NOT EXISTS bad(x INT)", [])
                .map(|_| ())
                .map_err(|e| crate::storage_error(&e))
        });
        assert!(ro_err.is_err());

        for _ in 0..3 {
            let count: i64 = service
                .read_blocking(|store| {
                    let mut stmt = store
                        .conn
                        .prepare_cached("SELECT COUNT(*) FROM accounts")
                        .map_err(|e| crate::storage_error(&e))?;
                    stmt.query_row([], |row| row.get(0))
                        .map_err(|e| crate::storage_error(&e))
                })
                .expect("read accounts count");
            assert_eq!(count, 0);
        }

        service.shutdown();
    }

    #[test]
    fn unsupported_reconciliation_downgrades_after_retry_limit_and_can_be_purged() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account_id = Uuid::new_v4();
        let acc = Account {
            id: account_id,
            email: "dead@example.com".to_owned(),
            display_name: "Dead".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::Password,
            status: AccountStatus::Active,
        };
        store.insert_account(&acc).expect("account");
        let op = OutboxOperation {
            id: Uuid::new_v4(),
            account_id,
            kind: OutboxOperationKind::SetFlags,
            payload_json: "{}".to_owned(),
            status: OutboxOperationStatus::Pending,
            retry_count: 0,
            last_error_json: None,
        };
        store.enqueue_outbox_operation(&op).expect("enqueue");
        store
            .require_outbox_operation_remote_verification(op.id, r#"{"code":"UNKNOWN"}"#)
            .expect("hold");
        for i in 0..OUTBOX_MAX_AUTOMATIC_RETRIES {
            store
                .apply_outbox_reconciliation_result(
                    op.id,
                    OutboxReconciliationResult::Unknown {
                        reason_code: "UNSUPPORTED_RECONCILIATION".to_owned(),
                    },
                    100 + i64::from(i) * 90_000,
                )
                .expect("apply");
        }
        assert!(
            store
                .list_outbox_operations_requiring_verification(10)
                .expect("verif")
                .is_empty()
        );
        assert!(
            store
                .list_due_outbox_reconciliation_operations(i64::MAX, 10)
                .expect("due")
                .is_empty()
        );
        assert!(
            store
                .list_outbox_operations_requiring_attention(10)
                .expect("attn")
                .is_empty()
        );
        let failed = store
            .list_failed_reconciliation_outbox_operations(10)
            .expect("list failed");
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].id, op.id);
        assert_eq!(
            store
                .purge_failed_reconciliation_outbox_operations(None)
                .expect("purge"),
            1
        );
        assert!(
            store
                .list_failed_reconciliation_outbox_operations(10)
                .expect("empty")
                .is_empty()
        );
    }
}
