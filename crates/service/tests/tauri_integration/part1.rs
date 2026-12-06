use super::*;

// ============================================================
// 测试1: 账户管理流程
// ============================================================

#[test]
fn account_lifecycle() {
    let store = MailboxStore::open(":memory:").expect("store 打开");

    // 1) 创建账户
    let account_id = Uuid::new_v4();
    let account = Account {
        id: account_id,
        email: "test@example.com".to_owned(),
        display_name: "Test User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };

    store.insert_account(&account).expect("insert account");

    // 2) 列出账户
    let accounts = store.list_accounts().expect("list accounts");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].email, "test@example.com");
    assert_eq!(accounts[0].status, AccountStatus::Active);

    // 3) 删除账户
    store.delete_account(account_id).expect("delete account");
    let accounts = store.list_accounts().expect("list accounts after delete");
    assert_eq!(accounts.len(), 0);
}

// ============================================================
// 测试2: 文件夹管理流程
// ============================================================

#[test]
fn folder_management_flow() {
    let store = MailboxStore::open(":memory:").expect("store 打开");
    let account_id = Uuid::new_v4();

    // 创建账户
    store
        .insert_account(&Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("insert account");

    // 1) 创建文件夹
    let folder_id = Uuid::new_v4();
    let folder = Folder {
        id: folder_id,
        account_id,
        name: "Projects".to_owned(),
        path: "Projects".to_owned(),
        special_use: None,
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("insert folder");

    // 2) 列出文件夹
    let folders = store.list_folders(account_id).expect("list folders");
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].name, "Projects");
    assert_eq!(folders[0].path, "Projects");
    assert!(folders[0].subscribed);

    // 3) 删除文件夹
    store.delete_folder_local(folder_id).expect("delete folder");
    let folders = store
        .list_folders(account_id)
        .expect("list folders after delete");
    assert_eq!(folders.len(), 0);
}

// ============================================================
// 测试3: 邮件撰写流程
// ============================================================

#[test]
fn compose_message_flow() {
    let store = MailboxStore::open(":memory:").expect("store 打开");
    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    // 创建账户和文件夹
    store
        .insert_account(&Account {
            id: account_id,
            email: "sender@example.com".to_owned(),
            display_name: "Sender".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("insert account");

    store
        .insert_folder(&Folder {
            id: folder_id,
            account_id,
            name: "Drafts".to_owned(),
            path: "Drafts".to_owned(),
            special_use: Some(SpecialUse::Drafts),
            subscribed: true,
            parent_id: None,
        })
        .expect("insert folder");

    // 1) 模拟草稿保存
    let draft_message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Sender".to_owned()),
            address: "sender@example.com".to_owned(),
        },
        subject: "测试邮件".to_owned(),
        snippet: "这是一封测试邮件正文".to_owned(),
        seen: true,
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
    };

    store
        .insert_message_envelope(&draft_message)
        .expect("save draft");

    // 2) 验证草稿已保存
    let messages = store
        .list_message_envelopes_by_folder(folder_id, 100, 0)
        .expect("list drafts");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].subject, "测试邮件");

    // 3) 删除草稿
    store
        .delete_message(draft_message.id)
        .expect("delete draft");
    let messages = store
        .list_message_envelopes_by_folder(folder_id, 100, 0)
        .expect("list drafts after delete");
    assert_eq!(messages.len(), 0);
}

// ============================================================
// 测试4: 搜索流程
// ============================================================

#[test]
fn search_flow() {
    let store = MailboxStore::open(":memory:").expect("store 打开");
    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    // 创建账户和文件夹
    store
        .insert_account(&Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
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

    // 插入测试邮件并建立索引
    let test_subjects = vec![
        "发票通知：2024年第一季度",
        "项目进度报告",
        "发票已开具，请查收",
    ];

    let mut message_ids = Vec::new();
    for subject in test_subjects {
        let message_id = Uuid::new_v4();
        message_ids.push(message_id);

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
            .expect("insert message");

        // 建立搜索索引
        store
            .index_message_content(
                message_id,
                "test@example.com",
                "user@example.com",
                subject,
                &format!("{subject} 内容"),
                "",
            )
            .expect("index content");
    }

    // 1) 执行搜索
    let results = store.search_messages("发票").expect("search");
    assert_eq!(results.len(), 2, "应找到2封包含'发票'的邮件");

    // 2) 验证搜索结果包含正确的邮件
    assert!(results.contains(&message_ids[0]));
    assert!(results.contains(&message_ids[2]));

    // 3) 测试空搜索
    let results = store.search_messages("").expect("empty search");
    assert_eq!(results.len(), 0, "空搜索应返回0条结果");

    // 4) 测试无结果搜索
    let results = store
        .search_messages("不存在的内容")
        .expect("no result search");
    assert_eq!(results.len(), 0, "无结果搜索应返回0条结果");
}

// ============================================================
// 测试5: 邮件列表与分页流程
// ============================================================

#[test]
fn message_list_pagination_flow() {
    let store = MailboxStore::open(":memory:").expect("store 打开");
    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    // 创建账户和文件夹
    store
        .insert_account(&Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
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
    for i in 0..25 {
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

    // 1) 测试第一页
    let page1 = store
        .list_message_envelopes_by_folder(folder_id, 10, 0)
        .expect("list page 1");
    assert_eq!(page1.len(), 10, "第一页应有10封邮件");

    // 2) 测试第二页
    let page2 = store
        .list_message_envelopes_by_folder(folder_id, 10, 10)
        .expect("list page 2");
    assert_eq!(page2.len(), 10, "第二页应有10封邮件");

    // 3) 测试第三页（最后一页）
    let page3 = store
        .list_message_envelopes_by_folder(folder_id, 10, 20)
        .expect("list page 3");
    assert_eq!(page3.len(), 5, "第三页应有5封邮件");

    // 4) 验证分页不重复
    let page1_ids: Vec<_> = page1.iter().map(|e| e.id).collect();
    let page2_ids: Vec<_> = page2.iter().map(|e| e.id).collect();
    let page3_ids: Vec<_> = page3.iter().map(|e| e.id).collect();

    assert!(
        page1_ids.iter().all(|id| !page2_ids.contains(id)),
        "第1页和第2页不应重复"
    );
    assert!(
        page1_ids.iter().all(|id| !page3_ids.contains(id)),
        "第1页和第3页不应重复"
    );
    assert!(
        page2_ids.iter().all(|id| !page3_ids.contains(id)),
        "第2页和第3页不应重复"
    );

    // 5) 验证总数
    let total = store.message_count().expect("get count");
    assert_eq!(total, 25, "应有25封邮件");
}
