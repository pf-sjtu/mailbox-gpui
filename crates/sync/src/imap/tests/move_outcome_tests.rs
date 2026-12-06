use super::*;
use mailbox_backends::imap::ImapMoveMethod;
use std::sync::atomic::{AtomicUsize, Ordering};

struct MovingSource {
    store: Arc<Mutex<MailboxStore>>,
    target: mailbox_core::FolderId,
    calls: AtomicUsize,
}

#[async_trait]
impl ImapBackendSource for MovingSource {
    async fn fetch_message_body(
        &self,
        _: &ImapBackendAuth,
        _: &str,
        _: u32,
        _: u64,
    ) -> AppResult<Vec<u8>> {
        unreachable!("move-only protocol source")
    }
    async fn set_flag(
        &self,
        _: &ImapBackendAuth,
        _: &str,
        _: u32,
        _: &str,
        _: bool,
        _: u64,
    ) -> AppResult<()> {
        unreachable!("move-only protocol source")
    }
    async fn move_uid_message(
        &self,
        _: &ImapBackendAuth,
        _: &str,
        _: u32,
        _: &str,
    ) -> AppResult<ImapMoveOutcome> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        // 远端COPY完成后，本地目录被另一任务删除，令随后的本地提交确定失败。
        self.store
            .lock()
            .unwrap()
            .delete_folder_local(self.target)?;
        Ok(ImapMoveOutcome {
            method: ImapMoveMethod::CopyUidExpunge,
            new_uid: Some(88),
            uid_validity: Some(9),
        })
    }
}

#[tokio::test]
async fn remote_move_success_with_local_commit_failure_requires_verification() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_folder(&store);
    let target = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Target".to_owned(),
        path: "Target".to_owned(),
        special_use: None,
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&target).unwrap();
    let message_id = seed_message_mapping(&store, account.id, inbox.id, 7);
    let store = Arc::new(Mutex::new(store));
    let source = Arc::new(MovingSource {
        store: store.clone(),
        target: target.id,
        calls: AtomicUsize::new(0),
    });
    let backend = ImapMailboxBackend::new(
        account.id,
        store.clone(),
        source.clone(),
        ImapBackendAuth {
            username: "synthetic".to_owned(),
            secret: "synthetic".to_owned(),
            secret_kind: ImapAuthKind::Password,
        },
    );
    let error = backend
        .move_message(message_id, target.id)
        .await
        .unwrap_err();
    assert_eq!(source.calls.load(Ordering::SeqCst), 1);
    assert!(
        matches!(error, AppError::Network { ref code, retryable: false, .. } if code == "IMAP_WRITE_OUTCOME_UNKNOWN"),
        "remote side effect must remain visible across local failure, got {error:?}"
    );
    assert!(
        store
            .lock()
            .unwrap()
            .imap_uid_by_message_id(message_id)
            .unwrap()
            .is_some()
    );
}
