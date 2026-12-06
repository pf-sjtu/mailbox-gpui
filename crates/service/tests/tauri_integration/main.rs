#![allow(clippy::wildcard_imports)]
//! Tauri 命令集成测试：覆盖账户管理、邮件收发、搜索等核心流程的端到端验证
//!
//! 这些测试模拟 Tauri 命令调用，验证从 UI 层到 core/storage 层的完整链路。

use mailbox_core::*;
use mailbox_storage::MailboxStore;
use uuid::Uuid;

// ============================================================
// 测试6: 统一收件箱流程
// ============================================================

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "集成测试需保持统一收件箱完整建库、查询和断言流程"
)]
fn unified_inbox_flow() {
    let store = MailboxStore::open(":memory:").expect("store 打开");

    // 创建两个账户
    let account1_id = Uuid::new_v4();
    let account2_id = Uuid::new_v4();

    store
        .insert_account(&Account {
            id: account1_id,
            email: "user1@example.com".to_owned(),
            display_name: "User1".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("insert account1");

    store
        .insert_account(&Account {
            id: account2_id,
            email: "user2@example.com".to_owned(),
            display_name: "User2".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("insert account2");

    // 创建两个账户的INBOX
    let folder1_id = Uuid::new_v4();
    let folder2_id = Uuid::new_v4();

    store
        .insert_folder(&Folder {
            id: folder1_id,
            account_id: account1_id,
            name: "Inbox".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        })
        .expect("insert folder1");

    store
        .insert_folder(&Folder {
            id: folder2_id,
            account_id: account2_id,
            name: "Inbox".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        })
        .expect("insert folder2");

    // 插入测试邮件到两个账户
    for i in 0..3 {
        store
            .insert_message_envelope(&MessageEnvelope {
                id: Uuid::new_v4(),
                account_id: account1_id,
                folder_id: folder1_id,
                from: EmailAddress {
                    display_name: None,
                    address: "user1@example.com".to_owned(),
                },
                subject: format!("账户1邮件 #{i}"),
                snippet: format!("账户1邮件 #{i} 内容"),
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
            .expect("insert message1");
    }

    for i in 0..2 {
        store
            .insert_message_envelope(&MessageEnvelope {
                id: Uuid::new_v4(),
                account_id: account2_id,
                folder_id: folder2_id,
                from: EmailAddress {
                    display_name: None,
                    address: "user2@example.com".to_owned(),
                },
                subject: format!("账户2邮件 #{i}"),
                snippet: format!("账户2邮件 #{i} 内容"),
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
            .expect("insert message2");
    }

    // 1) 查询账户1的邮件
    let messages1 = store
        .list_message_envelopes_by_folder(folder1_id, 100, 0)
        .expect("list account1 messages");
    assert_eq!(messages1.len(), 3, "账户1应有3封邮件");

    // 2) 查询账户2的邮件
    let messages2 = store
        .list_message_envelopes_by_folder(folder2_id, 100, 0)
        .expect("list account2 messages");
    assert_eq!(messages2.len(), 2, "账户2应有2封邮件");

    // 3) 验证邮件属于正确的账户
    for msg in &messages1 {
        assert_eq!(msg.account_id, account1_id);
    }
    for msg in &messages2 {
        assert_eq!(msg.account_id, account2_id);
    }
}

mod part1;
