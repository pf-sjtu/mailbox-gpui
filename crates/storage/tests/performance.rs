//! 海量数据列表与检索性能测试。

use std::time::{Duration, Instant};

use mailbox_core::{Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_storage::{MailboxStore, SearchDocument};
use uuid::Uuid;

const DEFAULT_PERF_MESSAGES: usize = 100_000;
const PAGE_SIZE: u32 = 50;
const LIST_BUDGET: Duration = Duration::from_millis(200);
const SEARCH_BUDGET: Duration = Duration::from_millis(300);

#[test]
#[ignore = "需要写入十万级 SQLite/FTS5 数据，手动运行以验证本机性能"]
fn lists_and_searches_one_hundred_thousand_messages_within_budget() {
    let message_count = std::env::var("MAILBOX_PERF_MESSAGES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(DEFAULT_PERF_MESSAGES);
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&db_path).expect("storage opens");
    let (account, folder) = seed_account_and_folder(&store);
    let messages = (0..message_count)
        .map(|index| message(account.id, folder.id, index))
        .collect::<Vec<_>>();

    let insert_started = Instant::now();
    store
        .insert_message_envelopes(&messages)
        .expect("bulk messages insert");
    let insert_elapsed = insert_started.elapsed();
    println!("bulk envelope insert messages={message_count} elapsed={insert_elapsed:?}");
    let documents = messages
        .iter()
        .enumerate()
        .map(|(index, message)| SearchDocument {
            message_id: message.id,
            sender: "alice@example.com",
            recipients: "user@example.com",
            subject: &message.subject,
            body: if index == message_count / 2 {
                "唯一性能关键发票 PDF"
            } else {
                "普通同步正文"
            },
            attachment_name: "invoice.pdf",
        })
        .collect::<Vec<_>>();
    let index_started = Instant::now();
    store
        .insert_new_message_documents(&documents)
        .expect("bulk search index inserts");
    store
        .optimize_search_index()
        .expect("search index optimizes");
    let index_elapsed = index_started.elapsed();
    println!("bulk index and optimize messages={message_count} elapsed={index_elapsed:?}");

    let list_started = Instant::now();
    let page = store
        .list_message_ids_by_folder(folder.id, PAGE_SIZE, 0)
        .expect("page lists");
    let list_elapsed = list_started.elapsed();
    assert_eq!(page.len(), PAGE_SIZE as usize);

    let search_started = Instant::now();
    let hits = store
        .search_messages("唯一性能关键发票")
        .expect("search succeeds");
    let search_elapsed = search_started.elapsed();
    assert_eq!(hits.len(), 1);

    // 大库已全部索引时，维护检查不能对每封邮件重新全扫 FTS（旧查询为 O(N²)）。
    let repair_started = Instant::now();
    assert_eq!(
        store
            .reindex_missing_search_from_envelopes(1)
            .expect("index coverage check"),
        0
    );
    let repair_elapsed = repair_started.elapsed();
    assert!(
        repair_elapsed <= Duration::from_secs(2),
        "index coverage check: {repair_elapsed:?}"
    );

    println!(
        "perf messages={message_count} insert={insert_elapsed:?} index={index_elapsed:?} list={list_elapsed:?} search={search_elapsed:?} repair={repair_elapsed:?}"
    );
    assert!(list_elapsed <= LIST_BUDGET);
    assert!(search_elapsed <= SEARCH_BUDGET);
}

/// A10 基准：十万级 messages/attachments + 五百候选 blob 回收过滤。
/// 直接 rusqlite 灌库保证 setup 足够快；探测本身走 `MailboxStore` 公开 API。
#[test]
#[ignore = "需要写入十万级 SQLite 数据，手动运行以验证本机性能"]
fn filters_orphaned_blob_refs_within_budget_at_hundred_thousand_scale() {
    const MESSAGES: usize = 100_000;
    const ATTACHMENTS: usize = 100_000;
    const CANDIDATES: usize = 500;
    const WARMUP: usize = 3;
    const ROUNDS: usize = 20;
    const P95_BUDGET: Duration = Duration::from_secs(1);

    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    let (account_id, folder_id) = {
        let store = MailboxStore::open(&db_path).expect("storage opens");
        let (account, folder) = seed_account_and_folder(&store);
        (account.id.to_string(), folder.id.to_string())
    };

    let seed_started = Instant::now();
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw sqlite opens");
        conn.execute_batch("PRAGMA foreign_keys = ON; BEGIN")
            .expect("begin");
        {
            let mut message_stmt = conn
                .prepare(
                    "INSERT INTO messages (id, account_id, folder_id, from_address, subject, snippet, body_ref)
                     VALUES (?1, ?2, ?3, 'alice@example.com', ?4, 'snippet', ?5)",
                )
                .expect("message stmt");
            let mut attachment_stmt = conn
                .prepare(
                    "INSERT INTO attachments (message_id, filename, mime_type, size, blob_ref)
                     VALUES (?1, 'a.pdf', 'application/pdf', 10, ?2)",
                )
                .expect("attachment stmt");
            for index in 0..MESSAGES {
                let message_id = Uuid::new_v4().to_string();
                message_stmt
                    .execute((
                        &message_id,
                        &account_id,
                        &folder_id,
                        format!("message {index:06}"),
                        format!("body-blob-{index:06}"),
                    ))
                    .expect("message inserts");
                attachment_stmt
                    .execute((&message_id, format!("att-blob-{index:06}")))
                    .expect("attachment inserts");
            }
            // 附件补齐到十万（首条消息多挂剩余附件）。
            for index in MESSAGES..ATTACHMENTS.max(MESSAGES) {
                attachment_stmt
                    .execute((Uuid::new_v4().to_string(), format!("att-blob-{index:06}")))
                    .expect("attachment inserts");
            }
        }
        conn.execute_batch("COMMIT").expect("commit");
    }
    let seed_elapsed = seed_started.elapsed();

    let store = MailboxStore::open(&db_path).expect("storage reopens");
    // 候选：一半仍在引用（body/attachment 各半）、一半孤儿、若干伪引用与重复项。
    let mut candidates: Vec<String> = Vec::with_capacity(CANDIDATES);
    for index in 0..CANDIDATES / 4 {
        candidates.push(format!("body-blob-{index:06}"));
        candidates.push(format!("att-blob-{index:06}"));
        candidates.push(format!("orphan-blob-{index:06}"));
        candidates.push("ews:itemid-pseudo".to_owned());
    }
    let duplicated: Vec<String> = candidates.iter().take(20).cloned().collect();
    candidates.extend(duplicated);
    candidates.truncate(CANDIDATES);

    for _ in 0..WARMUP {
        let _ = store
            .filter_orphaned_blob_refs(&candidates)
            .expect("warmup filter");
    }
    let mut timings = Vec::with_capacity(ROUNDS);
    let mut orphan_count = 0usize;
    for _ in 0..ROUNDS {
        let started = Instant::now();
        let orphans = store
            .filter_orphaned_blob_refs(&candidates)
            .expect("filter succeeds");
        timings.push(started.elapsed());
        orphan_count = orphans.len();
    }
    timings.sort();
    let p95 = timings[ROUNDS * 95 / 100];
    let max = timings[ROUNDS - 1];
    println!(
        "blob-gc perf messages={MESSAGES} attachments={ATTACHMENTS} candidates={} seed={seed_elapsed:?} orphans={orphan_count} p95={p95:?} max={max:?} timings={timings:?}",
        candidates.len()
    );
    // 500 候选中孤儿占 1/4（伪引用与重复不计），其余仍被引用不得误删。
    assert_eq!(orphan_count, CANDIDATES / 4);
    assert!(p95 <= P95_BUDGET, "p95 {p95:?} exceeds {P95_BUDGET:?}");
}

fn seed_account_and_folder(store: &MailboxStore) -> (Account, Folder) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    (account, folder)
}

fn message(account_id: Uuid, folder_id: Uuid, index: usize) -> MessageEnvelope {
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: format!("message {index:06}"),
        snippet: "snippet".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: index.is_multiple_of(10),
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

/// 生产 API：已有十万条 FTS 时提交 1000 封，而非仅测试无删除的插入辅助函数。
#[test]
#[ignore = "十万条合成索引生产提交预算"]
fn production_imap_commit_at_hundred_thousand_scale() {
    use mailbox_core::{ImapFolderState, ImapMessageUid};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("production.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (account, folder) = seed_account_and_folder(&store);
    let existing: Vec<_> = (0..100_000)
        .map(|i| {
            let mut envelope = message(account.id, folder.id, i);
            envelope.rfc_message_id = Some(format!("<{i}@example.test>"));
            if i % 10 == 2 {
                envelope.in_reply_to = Some(format!("<late-{i}@example.test>"));
            }
            envelope
        })
        .collect();
    let seed_started = Instant::now();
    store.insert_message_envelopes(&existing).unwrap();
    println!(
        "production RFC seed messages=100000 elapsed={:?}",
        seed_started.elapsed()
    );
    let documents: Vec<_> = existing
        .iter()
        .map(|m| SearchDocument {
            message_id: m.id,
            sender: "alice@example.com",
            recipients: "",
            subject: &m.subject,
            body: "body",
            attachment_name: "",
        })
        .collect();
    store.insert_new_message_documents(&documents).unwrap();
    let batch: Vec<_> = (0..1000)
        .map(|i| {
            let mut m = message(account.id, folder.id, 100_000 + i);
            m.rfc_message_id = Some(format!("<late-{}@example.test>", i * 10 + 2));
            let uid = ImapMessageUid {
                account_id: account.id,
                folder_id: folder.id,
                message_id: m.id,
                uid_validity: 1,
                uid: u32::try_from(i + 1).unwrap(),
            };
            (m, uid)
        })
        .collect();
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(1),
        uid_next: Some(1001),
        highest_modseq: None,
        cursor_json: "{}".into(),
        error_json: None,
    };
    let start = Instant::now();
    store
        .commit_imap_envelope_batch_with_delivery_if_cursor(account.id, &state, &batch, false, None)
        .unwrap();
    let elapsed = start.elapsed();
    println!("production IMAP commit existing=100000 batch=1000 elapsed={elapsed:?}");
    assert!(
        elapsed < Duration::from_secs(3),
        "production commit: {elapsed:?}"
    );
    let conn = rusqlite::Connection::open(&path).unwrap();
    let matching_threads: u32 = conn
        .query_row(
            "SELECT COUNT(*) FROM messages p JOIN messages c ON c.thread_id=p.thread_id
             WHERE p.id=?1 AND c.id=?2",
            (batch[0].0.id.to_string(), existing[2].id.to_string()),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(matching_threads, 1);
    assert_eq!(store.search_messages("message").unwrap().len().min(1), 1);
}
