#[allow(unused_imports)]
use super::*;

use mailbox_core::{Account, AccountStatus, AuthType, EmailAddress, ProtocolKind};
use std::sync::Mutex as StdMutex;
use uuid::Uuid;

#[derive(Default)]
struct FakeJmapSource {
    mailboxes: Vec<JmapMailbox>,
    email_state: String,
    pages: StdMutex<Vec<Vec<String>>>,
    emails: Vec<JmapEmail>,
    changes: Option<JmapChanges>,
    change_pages: StdMutex<std::collections::VecDeque<JmapChanges>>,
    delta_states: StdMutex<Vec<String>>,
    query_calls: StdMutex<Vec<(String, u32, u32)>>,
}

#[async_trait]
impl JmapSource for FakeJmapSource {
    async fn list_mailboxes(&self) -> AppResult<Vec<JmapMailbox>> {
        Ok(self.mailboxes.clone())
    }

    async fn email_state(&self) -> AppResult<String> {
        Ok(self.email_state.clone())
    }

    async fn query_account_email_page(
        &self,
        position: u32,
        limit: u32,
    ) -> AppResult<(String, Vec<String>)> {
        self.query_email_ids("all", position, limit)
            .await
            .map(|ids| ("query-1".to_owned(), ids))
    }

    async fn query_email_ids(
        &self,
        mailbox_id: &str,
        position: u32,
        limit: u32,
    ) -> AppResult<Vec<String>> {
        self.query_calls.lock().expect("query calls lock").push((
            mailbox_id.to_owned(),
            position,
            limit,
        ));
        let mut pages = self.pages.lock().expect("pages lock");
        if pages.is_empty() {
            Ok(Vec::new())
        } else {
            Ok(pages.remove(0))
        }
    }

    async fn get_emails(&self, ids: &[String]) -> AppResult<Vec<JmapEmail>> {
        Ok(self
            .emails
            .iter()
            .filter(|email| ids.contains(&email.id))
            .cloned()
            .collect())
    }

    async fn email_changes(&self, since_state: &str) -> AppResult<JmapChanges> {
        self.delta_states
            .lock()
            .unwrap()
            .push(since_state.to_owned());
        if let Some(page) = self.change_pages.lock().unwrap().pop_front() {
            return Ok(page);
        }
        self.changes.clone().ok_or_else(|| {
            AppError::validation("FAKE_NO_CHANGES", "fake source has no changes configured")
        })
    }
}

#[tokio::test]
async fn account_bootstrap_resumes_offset_then_drains_changes_pages() {
    let temp = tempfile::tempdir().unwrap();
    let db =
        mailbox_storage::DbService::open_app(&mailbox_core::AppPaths::from_config_dir(temp.path()))
            .unwrap();
    let (account, folder) = db
        .write(|store| {
            let account = seed_account(store);
            let folder = jmap_mailbox_to_folder(account, &mailbox("inbox", "Inbox", Some("inbox")));
            store.upsert_jmap_sync_folder(&folder)?;
            Ok((account, folder))
        })
        .await
        .unwrap();
    let folders = std::collections::HashMap::from([("inbox".to_owned(), folder)]);
    let ids: Vec<_> = (0..9).map(|number| format!("e{number}")).collect();
    let source = FakeJmapSource {
        email_state: "baseline".to_owned(),
        pages: StdMutex::new(ids.iter().map(|id| vec![id.clone()]).collect()),
        emails: ids.iter().map(|id| email(id, "inbox", &[])).collect(),
        change_pages: StdMutex::new(std::collections::VecDeque::from([
            JmapChanges {
                new_state: "delta-1".to_owned(),
                has_more_changes: true,
                created: vec![],
                updated: vec![],
                destroyed: vec!["e8".to_owned()],
                cannot_calculate_changes: false,
            },
            JmapChanges {
                new_state: "delta-2".to_owned(),
                has_more_changes: false,
                created: vec![],
                updated: vec![],
                destroyed: vec![],
                cannot_calculate_changes: false,
            },
        ])),
        ..Default::default()
    };
    let (first, _) = sync_jmap_account(&db, &source, account, &folders, || false)
        .await
        .unwrap();
    assert_eq!(first, 8);
    assert!(source.delta_states.lock().unwrap().is_empty());
    let (second, _) = sync_jmap_account(&db, &source, account, &folders, || false)
        .await
        .unwrap();
    assert_eq!(second, 1);
    assert_eq!(source.query_calls.lock().unwrap()[8].1, 8);
    assert_eq!(
        *source.delta_states.lock().unwrap(),
        ["baseline", "delta-1"]
    );
    let state = db
        .read(move |store| store.jmap_account_state(account))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.email_state.as_deref(), Some("delta-2"));
}

fn mailbox(id: &str, name: &str, role: Option<&str>) -> JmapMailbox {
    JmapMailbox {
        id: id.to_owned(),
        name: name.to_owned(),
        parent_id: None,
        role: role.map(ToOwned::to_owned),
        sort_order: 0,
    }
}

fn email(id: &str, mailbox_id: &str, keywords: &[&str]) -> JmapEmail {
    JmapEmail {
        date_epoch: None,
        id: id.to_owned(),
        mailbox_ids: vec![mailbox_id.to_owned()],
        keywords: keywords.iter().map(|kw| (*kw).to_owned()).collect(),
        from: Some(EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }),
        subject: format!("subject-{id}"),
        preview: format!("preview-{id}"),
        has_attachment: false,
        message_ids: None,
        in_reply_to: None,
        references: None,
    }
}

#[path = "threading_tests.rs"]
mod threading_tests;

fn seed_account(store: &MailboxStore) -> AccountId {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::Jmap,
        auth_type: AuthType::OAuth2,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account.id
}

#[test]
fn production_jmap_page_keeps_baseline_separate_and_updates_membership() {
    let store = MailboxStore::open(":memory:").expect("store");
    let account_id = seed_account(&store);
    let old_folder = jmap_mailbox_to_folder(account_id, &mailbox("old", "Inbox", Some("inbox")));
    let new_folder =
        jmap_mailbox_to_folder(account_id, &mailbox("new", "Archive", Some("archive")));
    for folder in [&old_folder, &new_folder] {
        store.upsert_jmap_sync_folder(folder).expect("mailbox");
    }
    let mut state = JmapAccountState {
        account_id,
        mailbox_state: None,
        email_state: Some("legacy".to_owned()),
        error_json: None,
    };
    store
        .upsert_jmap_account_state(&state)
        .expect("legacy state");
    assert_eq!(store.jmap_bootstrap_state(account_id).unwrap(), None);
    let mail = email("email", "old", &[]);
    let mut envelope = jmap_email_to_envelope(account_id, old_folder.id, &mail);
    let mut mapping = JmapMessageMapping {
        account_id,
        folder_id: old_folder.id,
        message_id: envelope.id,
        email_id: mail.id,
    };
    state.email_state = None;
    let (count, _) = store
        .commit_jmap_sync_page(
            &state,
            &[(envelope.clone(), mapping.clone())],
            &[],
            Some("query-page-1"),
            Some("scan-one"),
        )
        .expect("bootstrap page");
    assert_eq!(count, 1);
    assert_eq!(
        store.jmap_bootstrap_state(account_id).unwrap().as_deref(),
        Some("query-page-1")
    );
    assert_eq!(
        store
            .jmap_account_state(account_id)
            .unwrap()
            .unwrap()
            .email_state
            .as_deref(),
        Some("legacy")
    );
    assert_eq!(
        store.jmap_stale_email_page(account_id, "scan-two").unwrap(),
        ["email"]
    );
    envelope.folder_id = new_folder.id;
    envelope.seen = true;
    mapping.folder_id = new_folder.id;
    state.email_state = Some("delta-2".to_owned());
    let (count, _) = store
        .commit_jmap_sync_page(
            &state,
            &[(envelope.clone(), mapping)],
            &[],
            Some("complete"),
            None,
        )
        .expect("moved");
    assert_eq!(count, 0);
    let stored = store.message_envelope(envelope.id).unwrap();
    assert_eq!(stored.folder_id, new_folder.id);
    assert!(stored.seen);
    store
        .commit_jmap_sync_page(&state, &[], &["email".to_owned()], Some("complete"), None)
        .expect("destroyed");
    assert!(store.message_envelope(envelope.id).is_err());
}

#[tokio::test]
async fn syncs_mailboxes_into_local_folders() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account_id = seed_account(&store);
    let source = FakeJmapSource {
        mailboxes: vec![
            mailbox("mb1", "Inbox", Some("inbox")),
            mailbox("mb2", "Archive", Some("archive")),
        ],
        ..Default::default()
    };

    let report = sync_jmap_mailboxes(&store, &source, account_id)
        .await
        .expect("mailbox sync succeeds");

    assert_eq!(report.folders.len(), 2);
    assert_eq!(report.folders[0].id, jmap_folder_id(account_id, "mb1"));
    assert_eq!(
        report.folders[0].special_use,
        Some(mailbox_core::SpecialUse::Inbox)
    );
    // upsert 幂等：再次同步不报错且文件夹数量不变。
    let again = sync_jmap_mailboxes(&store, &source, account_id)
        .await
        .expect("re-sync succeeds");
    assert_eq!(again.folders.len(), 2);
}

#[tokio::test]
async fn full_sync_ingests_emails_and_persists_state() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account_id = seed_account(&store);
    let mb = mailbox("mb1", "Inbox", Some("inbox"));
    store
        .upsert_folder(&jmap_mailbox_to_folder(account_id, &mb))
        .expect("folder upserts");
    let source = FakeJmapSource {
        email_state: "ES-1".to_owned(),
        pages: StdMutex::new(vec![vec!["e1".to_owned(), "e2".to_owned()]]),
        emails: vec![
            email("e1", "mb1", &["$seen"]),
            email("e2", "mb1", &["$flagged"]),
        ],
        ..Default::default()
    };

    let report = sync_jmap_folder_emails(
        &store,
        &source,
        &JmapFolderSyncRequest {
            account_id,
            mailbox: &mb,
            query_limit: 200,
        },
    )
    .await
    .expect("email sync succeeds");

    assert_eq!(report.inserted, 2);
    assert_eq!(report.skipped_existing, 0);
    assert_eq!(report.email_state, "ES-1");
    let folder_id = jmap_folder_id(account_id, "mb1");
    let envelopes = store
        .list_message_envelopes_by_folder(folder_id, 10, 0)
        .expect("list");
    assert_eq!(envelopes.len(), 2);
    assert_eq!(
        store
            .jmap_account_state(account_id)
            .expect("state")
            .unwrap()
            .email_state,
        Some("ES-1".to_owned())
    );
    // 再次全量：邮件已存在应全部跳过。
    let again = sync_jmap_folder_emails(
        &store,
        &source,
        &JmapFolderSyncRequest {
            account_id,
            mailbox: &mb,
            query_limit: 200,
        },
    )
    .await;
    // pages 已被消费，第二次 query 返回空 → inserted 0。
    assert_eq!(again.expect("second sync").inserted, 0);
}

#[tokio::test]
async fn incremental_applies_created_updated_destroyed() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account_id = seed_account(&store);
    let mb = mailbox("mb1", "Inbox", Some("inbox"));
    let folder_id = jmap_folder_id(account_id, "mb1");
    store
        .upsert_folder(&jmap_mailbox_to_folder(account_id, &mb))
        .expect("folder upserts");
    // 预置 e1（将被 destroyed）与 e2（将被 updated）。
    let seed_source = FakeJmapSource {
        email_state: "ES-1".to_owned(),
        pages: StdMutex::new(vec![vec!["e1".to_owned(), "e2".to_owned()]]),
        emails: vec![email("e1", "mb1", &[]), email("e2", "mb1", &[])],
        ..Default::default()
    };
    sync_jmap_folder_emails(
        &store,
        &seed_source,
        &JmapFolderSyncRequest {
            account_id,
            mailbox: &mb,
            query_limit: 200,
        },
    )
    .await
    .expect("seed sync");

    let changes_source = FakeJmapSource {
        changes: Some(JmapChanges {
            has_more_changes: false,
            new_state: "ES-2".to_owned(),
            created: vec!["e3".to_owned()],
            updated: vec!["e2".to_owned()],
            destroyed: vec!["e1".to_owned()],
            cannot_calculate_changes: false,
        }),
        emails: vec![
            email("e3", "mb1", &["$seen"]),
            email("e2", "mb1", &["$flagged"]),
        ],
        ..Default::default()
    };

    let report = sync_jmap_email_changes(&store, &changes_source, account_id)
        .await
        .expect("incremental succeeds");

    assert_eq!(report.created, 1);
    assert_eq!(report.updated, 1);
    assert_eq!(report.destroyed, 1);
    assert_eq!(report.new_state, "ES-2");
    // e1 删除，e3 新增，e2 更新为 flagged。
    let envelopes = store
        .list_message_envelopes_by_folder(folder_id, 10, 0)
        .expect("list");
    assert_eq!(envelopes.len(), 2);
    let e2 = envelopes
        .iter()
        .find(|env| env.id == mailbox_backends::jmap_message_id(account_id, "e2"))
        .expect("e2 exists");
    assert!(e2.flagged);
    assert_eq!(
        store
            .jmap_account_state(account_id)
            .expect("state")
            .unwrap()
            .email_state,
        Some("ES-2".to_owned())
    );
}

#[tokio::test]
async fn incremental_reports_cannot_calculate_changes_without_advancing() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account_id = seed_account(&store);
    store
        .upsert_jmap_account_state(&JmapAccountState {
            account_id,
            mailbox_state: None,
            email_state: Some("ES-1".to_owned()),
            error_json: None,
        })
        .expect("state seeds");
    let source = FakeJmapSource {
        changes: Some(JmapChanges {
            has_more_changes: false,
            new_state: String::new(),
            created: Vec::new(),
            updated: Vec::new(),
            destroyed: Vec::new(),
            cannot_calculate_changes: true,
        }),
        ..Default::default()
    };

    let report = sync_jmap_email_changes(&store, &source, account_id)
        .await
        .expect("incremental succeeds");

    assert!(report.cannot_calculate_changes);
    // 游标未前移。
    assert_eq!(
        store
            .jmap_account_state(account_id)
            .expect("state")
            .unwrap()
            .email_state,
        Some("ES-1".to_owned())
    );
}

#[tokio::test]
async fn incremental_requires_persisted_state() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account_id = seed_account(&store);
    let source = FakeJmapSource::default();

    let error = sync_jmap_email_changes(&store, &source, account_id)
        .await
        .expect_err("missing state rejected");
    assert!(matches!(error, AppError::Validation { .. }));
}

#[tokio::test]
async fn backend_lists_cached_folders_and_envelopes() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account_id = seed_account(&store);
    let mb = mailbox("mb1", "Inbox", Some("inbox"));
    store
        .upsert_folder(&jmap_mailbox_to_folder(account_id, &mb))
        .expect("folder upserts");
    let source = FakeJmapSource {
        email_state: "ES-1".to_owned(),
        pages: StdMutex::new(vec![vec!["e1".to_owned()]]),
        emails: vec![email("e1", "mb1", &[])],
        ..Default::default()
    };
    sync_jmap_folder_emails(
        &store,
        &source,
        &JmapFolderSyncRequest {
            account_id,
            mailbox: &mb,
            query_limit: 200,
        },
    )
    .await
    .expect("seed sync");

    let backend = JmapMailboxBackend::new(account_id, Arc::new(Mutex::new(store)));
    let folders = backend.list_folders().await.expect("folders");
    assert_eq!(folders.len(), 1);
    let envelopes = backend
        .fetch_envelopes(jmap_folder_id(account_id, "mb1"), 0, 10)
        .await
        .expect("envelopes");
    assert_eq!(envelopes.len(), 1);
    // 写操作在读模型阶段未接线。
    let err = backend
        .fetch_message_body(jmap_message_id(account_id, "e1"))
        .await
        .expect_err("body not wired");
    assert!(matches!(err, AppError::Validation { .. }));
}

use mailbox_backends::jmap_message_id;
