//! 专属 DB actor 的并发、panic 与关闭语义。

use mailbox_core::{Account, AccountStatus, AppPaths, AuthType, ProtocolKind};
use mailbox_storage::{DbService, MailboxStore};
use std::sync::Arc;
use uuid::Uuid;

fn account() -> Account {
    Account {
        id: Uuid::new_v4(),
        email: format!("{}@example.test", Uuid::new_v4()),
        display_name: "actor".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    }
}

#[test]
fn service_serializes_two_writers_while_readers_return_typed_results() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service = Arc::new(
        DbService::open_app(&AppPaths::from_config_dir(dir.path())).expect("service opens"),
    );
    let first = Arc::clone(&service);
    let second = Arc::clone(&service);
    let one = std::thread::spawn(move || {
        let row = account();
        first
            .write_blocking(move |store| store.insert_account(&row))
            .expect("first write");
    });
    let two = std::thread::spawn(move || {
        let row = account();
        second
            .write_blocking(move |store| store.insert_account(&row))
            .expect("second write");
    });
    one.join().expect("first joins");
    two.join().expect("second joins");
    let count_one = service
        .read_blocking(MailboxStore::account_count)
        .expect("reader one");
    let count_two = service
        .read_blocking(MailboxStore::account_count)
        .expect("reader two");
    assert_eq!((count_one, count_two), (2, 2));
}

#[test]
fn panicking_job_returns_typed_error_and_worker_keeps_serving() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service =
        DbService::open_app(&AppPaths::from_config_dir(dir.path())).expect("service opens");
    let error = service
        .write_blocking(|_| -> mailbox_core::AppResult<()> { panic!("test panic") })
        .expect_err("panic reports error");
    assert!(error.to_string().contains("DB_SERVICE_JOB_PANIC"));
    assert_eq!(
        service
            .read_blocking(MailboxStore::account_count)
            .expect("worker survived"),
        0
    );
}

#[tokio::test]
async fn async_calls_and_shutdown_are_explicit() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service =
        DbService::open_app(&AppPaths::from_config_dir(dir.path())).expect("service opens");
    assert_eq!(
        service
            .read(MailboxStore::account_count)
            .await
            .expect("async read"),
        0
    );
    service.shutdown();
    let error = service
        .read(MailboxStore::account_count)
        .await
        .expect_err("stopped service rejects");
    assert!(error.to_string().contains("DB_SERVICE_STOPPED"));
}

#[tokio::test]
async fn heavy_search_has_its_own_reader_and_observes_writer_versions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service =
        DbService::open_app(&AppPaths::from_config_dir(dir.path())).expect("service opens");
    let before = service
        .read_search(MailboxStore::search_data_version)
        .await
        .expect("version");
    let (ready, started) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let heavy = service.clone();
    let search = tokio::spawn(async move {
        heavy
            .read_search(move |_| {
                ready.send(()).expect("search starts");
                blocked.recv().expect("search released");
                Ok(())
            })
            .await
    });
    started.await.expect("search started");
    let row = account();
    service
        .write(move |store| store.insert_account(&row))
        .await
        .expect("write while search blocked");
    assert_eq!(
        service
            .read(MailboxStore::account_count)
            .await
            .expect("normal read"),
        1
    );
    release.send(()).expect("release search");
    search.await.expect("joins").expect("search succeeds");
    let after = service
        .read_search(MailboxStore::search_data_version)
        .await
        .expect("version");
    assert_ne!(before, after);
}
