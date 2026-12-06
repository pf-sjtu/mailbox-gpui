#![allow(clippy::wildcard_imports)]
//! AI 脱敏存储层测试（ai-deid-gateway design D5）：
//! schema 37 新表、全局实体字典、span 档案 BLOB 往返、级联删除与实体 GC。

#[path = "support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse,
};
use mailbox_storage::{DeidSpan, MailboxStore, SCHEMA_VERSION};
use uuid::Uuid;

fn insert_minimal_message(store: &MailboxStore) -> mailbox_core::MessageId {
    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();
    let message_id = Uuid::new_v4();
    store
        .insert_account(&Account {
            id: account_id,
            email: "user@example.com".to_owned(),
            display_name: "User".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("account inserts");
    store
        .insert_folder(&Folder {
            id: folder_id,
            account_id,
            name: "Inbox".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        })
        .expect("folder inserts");
    store
        .insert_message_envelope(&MessageEnvelope {
            id: message_id,
            account_id,
            folder_id,
            from: EmailAddress {
                display_name: Some("Alice".to_owned()),
                address: "alice@example.com".to_owned(),
            },
            subject: "脱敏测试".to_owned(),
            snippet: "body".to_owned(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: None,
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        })
        .expect("message inserts");
    message_id
}

#[test]
fn fresh_open_creates_deid_tables_at_schema_37() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    assert_eq!(
        store.schema_version().expect("version reads"),
        SCHEMA_VERSION
    );
    assert!(
        store.table_exists("deid_entities").expect("table check"),
        "新库应创建 deid_entities"
    );
    assert!(
        store.table_exists("message_deid").expect("table check"),
        "新库应创建 message_deid"
    );
}

#[test]
fn upgrade_from_v36_recreates_deid_tables() {
    // 模拟旧库：删掉 v37 引入的两张表并把版本号降回 36，重新打开触发 migrate。
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("mailbox.sqlite");
    {
        let store = MailboxStore::open(&db_path).expect("storage opens");
        assert_eq!(
            store.schema_version().expect("version reads"),
            SCHEMA_VERSION
        );
    }
    legacy_search::rewrite(&db_path, 36);
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
        conn.execute_batch(
            "DROP TABLE message_deid;
             DROP TABLE deid_entities;
             DELETE FROM schema_migrations WHERE version >= 37;",
        )
        .expect("downgrade fixture");
    }
    let store = MailboxStore::open(&db_path).expect("storage reopens and migrates");
    assert_eq!(
        store.schema_version().expect("version reads"),
        SCHEMA_VERSION
    );
    assert!(store.table_exists("deid_entities").expect("table check"));
    assert!(store.table_exists("message_deid").expect("table check"));
}

#[test]
fn entity_get_or_create_is_idempotent_and_ordinals_are_per_kind() {
    let store = MailboxStore::open(":memory:").expect("storage opens");

    let first = store
        .deid_entity_get_or_create("PERSON", "张三", "张三")
        .expect("entity created");
    assert_eq!(first.ordinal, 1, "kind 内首条编号为 1");

    // 幂等：同 (kind, normalized) 返回同一条，original 保留首次形态。
    let again = store
        .deid_entity_get_or_create("PERSON", "张三", "Zhang San（别名形态）")
        .expect("entity hit");
    assert_eq!(again.id, first.id);
    assert_eq!(again.ordinal, first.ordinal);
    assert_eq!(again.original, "张三", "original 不覆盖，保留首次形态");

    // ordinal 单调、按 kind 独立。
    let second = store
        .deid_entity_get_or_create("PERSON", "李四", "李四")
        .expect("second person");
    assert_eq!(second.ordinal, 2);
    let email = store
        .deid_entity_get_or_create("EMAIL", "a@example.com", "A@Example.com")
        .expect("email entity");
    assert_eq!(email.ordinal, 1, "不同 kind 编号独立");

    // by_placeholder / lookup 读路径。
    assert_eq!(
        store
            .deid_entity_by_placeholder("EMAIL", 1)
            .expect("placeholder reads"),
        Some("A@Example.com".to_owned())
    );
    assert_eq!(
        store
            .deid_entity_by_placeholder("EMAIL", 99)
            .expect("placeholder reads"),
        None
    );
    assert_eq!(
        store
            .deid_entity_lookup("PERSON", "张三")
            .expect("lookup reads")
            .map(|record| record.id),
        Some(first.id)
    );
    assert_eq!(
        store
            .deid_entity_lookup("PERSON", "不存在")
            .expect("lookup reads"),
        None
    );

    // by_id 反查（message_deid 档案命中路径需要 kind/ordinal/original）。
    let by_id = store
        .deid_entity_by_id(first.id)
        .expect("by_id reads")
        .expect("entity found");
    assert_eq!(by_id.kind, "PERSON");
    assert_eq!(by_id.ordinal, first.ordinal);
    assert_eq!(by_id.normalized, "张三");
    assert_eq!(by_id.original, "张三");
    assert!(
        store
            .deid_entity_by_id(i64::MAX)
            .expect("by_id reads")
            .is_none()
    );
}

#[test]
fn message_deid_roundtrips_spans_blob() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let message_id = insert_minimal_message(&store);
    let entity = store
        .deid_entity_get_or_create("PERSON", "张三", "张三")
        .expect("entity created");
    let entity_id = u32::try_from(entity.id).expect("entity id fits u32");

    let spans = vec![
        DeidSpan {
            start: 0,
            end: 2,
            entity_id,
            split: 0,
        },
        DeidSpan {
            start: 10,
            end: 24,
            entity_id,
            split: 15,
        },
    ];
    let key = message_id.to_string();
    store
        .message_deid_put(&key, "hash-v1", "policy-1", "model-1", &spans)
        .expect("archive writes");

    let record = store
        .message_deid_get(&key, "hash-v1")
        .expect("archive reads")
        .expect("archive exists");
    assert_eq!(record.policy_version, "policy-1");
    assert_eq!(record.model_version, "model-1");
    assert_eq!(record.spans, spans, "BLOB 编解码应往返恒等");
    let stats = store.deid_storage_stats().expect("archive stats");
    assert_eq!(stats.entity_count, 1);
    assert_eq!(stats.entity_payload_bytes, 18, "中文实体按 UTF-8 字节统计");
    assert_eq!(stats.entities_inactive_30_days, 0);
    assert_eq!(stats.archive_count, 1);
    assert_eq!(stats.archive_payload_bytes, 32);
    assert_eq!(stats.archives_older_than_30_days, 0);

    // 未命中：不同 hash / 不同 message。
    assert_eq!(
        store
            .message_deid_get(&key, "hash-other")
            .expect("archive reads"),
        None
    );

    // INSERT OR REPLACE：同键覆盖。
    store
        .message_deid_put(&key, "hash-v1", "policy-2", "model-2", &spans[..1])
        .expect("archive overwrites");
    let replaced = store
        .message_deid_get(&key, "hash-v1")
        .expect("archive reads")
        .expect("archive exists");
    assert_eq!(replaced.policy_version, "policy-2");
    assert_eq!(replaced.spans.len(), 1);
}

#[test]
fn message_deid_cascades_with_message_delete() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let message_id = insert_minimal_message(&store);
    let entity = store
        .deid_entity_get_or_create("PERSON", "张三", "张三")
        .expect("entity created");
    let entity_id = u32::try_from(entity.id).expect("entity id fits u32");
    store
        .message_deid_put(
            &message_id.to_string(),
            "hash-v1",
            "policy-1",
            "model-1",
            &[DeidSpan {
                start: 0,
                end: 2,
                entity_id,
                split: 0,
            }],
        )
        .expect("archive writes");

    store.delete_message(message_id).expect("message deletes");

    assert_eq!(
        store
            .message_deid_get(&message_id.to_string(), "hash-v1")
            .expect("archive reads"),
        None,
        "删除邮件后 message_deid 档案应级联消失"
    );
    // 实体字典条目保留（档案删除不影响字典）。
    assert!(
        store
            .deid_entity_lookup("PERSON", "张三")
            .expect("lookup reads")
            .is_some()
    );
}

#[test]
fn entity_gc_removes_expired_unreferenced_only() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let message_id = insert_minimal_message(&store);
    let referenced = store
        .deid_entity_get_or_create("PERSON", "被引用", "被引用")
        .expect("referenced entity");
    let orphan_a = store
        .deid_entity_get_or_create("EMAIL", "a@example.com", "a@example.com")
        .expect("orphan entity");
    let orphan_b = store
        .deid_entity_get_or_create("URL", "https://example.com", "https://example.com/")
        .expect("orphan entity");
    let referenced_id = u32::try_from(referenced.id).expect("entity id fits u32");
    store
        .message_deid_put(
            &message_id.to_string(),
            "hash-v1",
            "policy-1",
            "model-1",
            &[DeidSpan {
                start: 0,
                end: 3,
                entity_id: referenced_id,
                split: 0,
            }],
        )
        .expect("archive writes");

    // 远端未来 cutoff：全部实体都「过期」，但被档案引用的必须保留。
    let removed = store.deid_entity_gc_unused(i64::MAX).expect("gc runs");
    assert_eq!(removed, 2, "过期且无引用的两条应被删除");
    assert!(
        store
            .deid_entity_lookup("PERSON", "被引用")
            .expect("lookup")
            .is_some(),
        "有引用的实体即使过期也应保留"
    );
    assert!(
        store
            .deid_entity_lookup("EMAIL", "a@example.com")
            .expect("lookup")
            .is_none()
    );
    assert_eq!(
        store
            .deid_entity_by_placeholder("URL", orphan_b.ordinal)
            .expect("placeholder"),
        None
    );
    let _ = orphan_a;

    // 未过期保留：cutoff 为 epoch 0 时什么都不删。
    let fresh = store
        .deid_entity_get_or_create("PHONE", "13800000000", "138-0000-0000")
        .expect("fresh entity");
    assert_eq!(
        store.deid_entity_gc_unused(0).expect("gc runs"),
        0,
        "cutoff 之前创建的实体未过期，不应被删"
    );
    assert!(
        store
            .deid_entity_lookup("PHONE", &fresh.normalized)
            .expect("lookup")
            .is_some()
    );
}
