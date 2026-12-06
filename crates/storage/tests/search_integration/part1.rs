use super::*;

// ============================================================
// 测试1: 邮件列表查询与分页
// ============================================================

#[test]
fn message_list_pagination() {
    let store = MailboxStore::open(":memory:").expect("store 打开");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    store
        .insert_account(&mailbox_core::Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: mailbox_core::ProtocolKind::ImapSmtp,
            auth_type: mailbox_core::AuthType::AppPassword,
            status: mailbox_core::AccountStatus::Active,
        })
        .expect("insert account");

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
        .expect("insert folder");

    // 批量插入测试邮件
    for i in 0..50 {
        let message_id = Uuid::new_v4();
        store
            .insert_message_envelope(&MessageEnvelope {
                id: message_id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: None,
                    address: "test@example.com".to_owned(),
                },
                subject: format!("分页测试邮件 #{i}"),
                snippet: format!("分页测试邮件 #{i} 内容"),
                seen: i % 2 == 0,
                flagged: i % 5 == 0,
                pinned: false,
                has_attachment: i % 3 == 0,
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
            .expect("insert message");
    }

    // 测试分页查询
    let page1 = store
        .list_message_envelopes_by_folder(folder_id, 20, 0)
        .expect("list page 1");
    assert_eq!(page1.len(), 20, "第一页应有20封邮件");

    let page2 = store
        .list_message_envelopes_by_folder(folder_id, 20, 20)
        .expect("list page 2");
    assert_eq!(page2.len(), 20, "第二页应有20封邮件");

    let page3 = store
        .list_message_envelopes_by_folder(folder_id, 20, 40)
        .expect("list page 3");
    assert_eq!(page3.len(), 10, "第三页应有10封邮件");

    // 验证分页不重复
    let page1_ids: Vec<_> = page1.iter().map(|e| e.id).collect();
    let page2_ids: Vec<_> = page2.iter().map(|e| e.id).collect();
    assert!(
        page1_ids.iter().all(|id| !page2_ids.contains(id)),
        "分页不应重复"
    );
}

// ============================================================
// 测试2: 邮件标志过滤
// ============================================================

#[test]
fn message_filter_by_flags() {
    let store = MailboxStore::open(":memory:").expect("store 打开");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    store
        .insert_account(&mailbox_core::Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: mailbox_core::ProtocolKind::ImapSmtp,
            auth_type: mailbox_core::AuthType::AppPassword,
            status: mailbox_core::AccountStatus::Active,
        })
        .expect("insert account");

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
        .expect("insert folder");

    // 插入不同标志的邮件
    let test_cases = vec![
        ("已读邮件", true, false),
        ("未读邮件", false, false),
        ("标星邮件", false, true),
        ("已读标星邮件", true, true),
    ];

    for (subject, seen, flagged) in test_cases {
        let message_id = Uuid::new_v4();
        store
            .insert_message_envelope(&MessageEnvelope {
                id: message_id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: None,
                    address: "test@example.com".to_owned(),
                },
                subject: subject.to_owned(),
                snippet: format!("{subject} 内容"),
                seen,
                flagged,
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
            .expect("insert message");
    }

    // 查询所有邮件
    let all_messages = store
        .list_message_envelopes_by_folder(folder_id, 100, 0)
        .expect("list all");
    assert_eq!(all_messages.len(), 4, "应有4封邮件");

    // 统计已读邮件
    let seen_count = all_messages.iter().filter(|e| e.seen).count();
    assert_eq!(seen_count, 2, "应有2封已读邮件");

    // 统计标星邮件
    let flagged_count = all_messages.iter().filter(|e| e.flagged).count();
    assert_eq!(flagged_count, 2, "应有2封标星邮件");
}

// ============================================================
// 测试3: 邮件计数统计
// ============================================================

#[test]
fn message_count_statistics() {
    let store = MailboxStore::open(":memory:").expect("store 打开");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    store
        .insert_account(&mailbox_core::Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: mailbox_core::ProtocolKind::ImapSmtp,
            auth_type: mailbox_core::AuthType::AppPassword,
            status: mailbox_core::AccountStatus::Active,
        })
        .expect("insert account");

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
        .expect("insert folder");

    // 插入测试邮件
    for i in 0..10 {
        let message_id = Uuid::new_v4();
        store
            .insert_message_envelope(&MessageEnvelope {
                id: message_id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: None,
                    address: "test@example.com".to_owned(),
                },
                subject: format!("统计测试邮件 #{i}"),
                snippet: format!("统计测试邮件 #{i} 内容"),
                seen: i % 2 == 0,
                flagged: i % 3 == 0,
                pinned: false,
                has_attachment: i % 4 == 0,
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
            .expect("insert message");
    }

    // 验证邮件计数
    let total_count = store.message_count().expect("get count");
    assert_eq!(total_count, 10, "应有10封邮件");

    // 验证文件夹列表
    let folders = store.list_folders(account_id).expect("list folders");
    assert_eq!(folders.len(), 1, "应有1个文件夹");
    assert_eq!(folders[0].path, "INBOX");
}

// ============================================================
// 测试4: 搜索功能验证（使用index_message_content）
// ============================================================

#[test]
fn search_with_indexed_content() {
    let store = MailboxStore::open(":memory:").expect("store 打开");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    store
        .insert_account(&mailbox_core::Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: mailbox_core::ProtocolKind::ImapSmtp,
            auth_type: mailbox_core::AuthType::AppPassword,
            status: mailbox_core::AccountStatus::Active,
        })
        .expect("insert account");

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
        .expect("insert folder");

    // 插入测试邮件
    let message_id = Uuid::new_v4();
    store
        .insert_message_envelope(&MessageEnvelope {
            id: message_id,
            account_id,
            folder_id,
            from: EmailAddress {
                display_name: None,
                address: "test@example.com".to_owned(),
            },
            subject: "测试发票邮件".to_owned(),
            snippet: "这是一封测试发票邮件".to_owned(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: true,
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
        .expect("insert message");

    // 建立搜索索引
    store
        .index_message_content(
            message_id,
            "test@example.com",
            "user@example.com",
            "测试发票邮件",
            "这是一封测试发票邮件，包含发票信息",
            "invoice.pdf",
        )
        .expect("index content");

    // 测试搜索
    let results = store.search_messages("发票").expect("search 发票");
    assert_eq!(results.len(), 1, "应找到1封包含'发票'的邮件");
    assert_eq!(results[0], message_id, "应返回正确的邮件ID");

    // 测试搜索附件名
    let results = store.search_messages("invoice").expect("search invoice");
    assert_eq!(results.len(), 1, "应找到1封包含附件名'invoice'的邮件");
}
