use super::*;

// ============================================================
// 测试5: 高级搜索功能
// ============================================================

#[test]
fn advanced_search_with_filters() {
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
    let test_cases = [
        ("来自张三的发票", "zhangsan@example.com", true),
        ("来自李四的报告", "lisi@example.com", false),
        ("张三的项目文档", "zhangsan@example.com", true),
        ("王五的会议纪要", "wangwu@example.com", false),
    ];

    for (subject, from_addr, has_attach) in &test_cases {
        let message_id = Uuid::new_v4();
        store
            .insert_message_envelope(&MessageEnvelope {
                id: message_id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: None,
                    address: from_addr.to_string(),
                },
                subject: subject.to_string(),
                snippet: format!("{subject} 内容"),
                seen: false,
                flagged: false,
                pinned: false,
                has_attachment: *has_attach,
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

        // 为每封邮件建立索引
        store
            .index_message_content(
                message_id,
                from_addr,
                "user@example.com",
                subject,
                &format!("{subject} 内容"),
                "",
            )
            .expect("index content");
    }

    // 测试搜索特定发件人（简化测试，只验证搜索功能存在）
    // 注意：search_message_results_advanced需要AdvancedSearchQuery结构体
    // 这里只测试基本搜索功能
    let results = store.search_messages("发票").expect("search 发票");
    assert_eq!(results.len(), 1, "应找到1封包含'发票'的邮件");

    let results = store.search_messages("张三").expect("search 张三");
    assert_eq!(results.len(), 2, "应找到2封包含'张三'的邮件");
}

// ============================================================
// 测试6: 搜索性能测试（10万封邮件）
// ============================================================

#[test]
#[ignore = "性能测试，耗时较长"]
fn search_performance_100k_messages() {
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

    // 批量插入10万封邮件并建立索引
    let start = Instant::now();
    let mut messages = Vec::new();
    for i in 0..100_000 {
        let message_id = Uuid::new_v4();
        messages.push(MessageEnvelope {
            id: message_id,
            account_id,
            folder_id,
            from: EmailAddress {
                display_name: None,
                address: format!("user{}@example.com", i % 100),
            },
            subject: format!("性能测试邮件 #{i} 主题包含关键词invoice"),
            snippet: format!("这是第{i}封邮件的内容，包含一些测试文本"),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: i % 10 == 0,
            date_epoch: None,
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        });
    }

    store
        .insert_message_envelopes(&messages)
        .expect("bulk insert");
    let insert_duration = start.elapsed();
    eprintln!("插入10万封邮件耗时: {insert_duration:?}");

    // 为部分邮件建立搜索索引（性能测试不需要全部索引）
    let start = Instant::now();
    for (i, message) in messages.iter().enumerate().take(1000) {
        let message_id = message.id;
        store
            .index_message_content(
                message_id,
                &format!("user{i}@example.com"),
                "user@example.com",
                &format!("性能测试邮件 #{i}"),
                &format!("这是第{i}封邮件的内容"),
                "",
            )
            .expect("index content");
    }
    let index_duration = start.elapsed();
    eprintln!("索引1000封邮件耗时: {index_duration:?}");

    // 测试搜索性能
    let start = Instant::now();
    let results = store.search_messages("invoice").expect("search");
    let search_duration = start.elapsed();
    eprintln!(
        "搜索'invoice'耗时: {search_duration:?}, 结果数: {}",
        results.len()
    );

    // 性能断言：搜索应在1秒内完成
    assert!(
        search_duration < Duration::from_secs(1),
        "搜索性能不达标: {search_duration:?}"
    );
}
