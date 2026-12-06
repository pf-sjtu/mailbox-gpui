use super::*;

// ============================================================
// 测试1: 完整账户生命周期
// ============================================================

#[test]
fn test_full_account_lifecycle() {
    use mailbox_core::{Account, AccountStatus, AuthType, ProtocolKind};
    use mailbox_storage::MailboxStore;

    let store = MailboxStore::open(":memory:").expect("store 打开");

    // 1) 创建账户
    let account_id = Uuid::new_v4();
    store
        .insert_account(&Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "测试用户".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("创建账户");
    println!("[OK] 账户创建成功");

    // 2) 验证账户
    let accounts = store.list_accounts().expect("列出账户");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].email, "test@example.com");
    println!("[OK] 账户验证通过");

    // 3) 更新状态
    store
        .update_account_status(account_id, AccountStatus::NeedsAuth)
        .expect("更新状态");
    let status = store.account_status(account_id).expect("获取状态");
    assert_eq!(status, AccountStatus::NeedsAuth);
    println!("[OK] 状态更新成功");

    // 4) 删除账户
    store.delete_account(account_id).expect("删除账户");
    assert_eq!(store.list_accounts().expect("列出账户").len(), 0);
    println!("[OK] 删除成功");
}

// ============================================================
// 测试2: 完整邮件同步流程
// ============================================================

#[test]
fn test_full_mail_sync_flow() {
    use mailbox_core::{
        Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
        SpecialUse,
    };
    use mailbox_storage::MailboxStore;

    let store = MailboxStore::open(":memory:").expect("store 打开");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    store
        .insert_account(&Account {
            id: account_id,
            email: "user@example.com".to_owned(),
            display_name: "User".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("创建账户");

    store
        .insert_folder(&Folder {
            id: folder_id,
            account_id,
            name: "INBOX".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        })
        .expect("创建文件夹");

    // 同步5封邮件
    for i in 0..5 {
        store
            .insert_message_envelope(&MessageEnvelope {
                id: Uuid::new_v4(),
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: Some(format!("发件人{i}")),
                    address: format!("sender{i}@example.com"),
                },
                subject: format!("邮件主题 #{i}"),
                snippet: format!("邮件摘要 #{i}"),
                seen: i % 2 == 0,
                flagged: i % 3 == 0,
                pinned: false,
                has_attachment: i % 4 == 0,
                date_epoch: Some(1_718_150_400 + i64::from(i) * 86400),
                thread_id: None,
                rfc_message_id: None,
                in_reply_to: None,
                snoozed_until_epoch: None,
                category_bucket: None,
                sub_kind: None,
                extracted_code: None,
                is_vip: false,
            })
            .expect("插入邮件");
    }

    println!("[OK] 5封邮件同步完成");

    // 验证
    let envelopes = store
        .list_message_envelopes_by_folder(folder_id, 100, 0)
        .expect("列出邮件");
    assert_eq!(envelopes.len(), 5);
    assert_eq!(store.message_count().expect("统计"), 5);

    let unread = envelopes.iter().filter(|e| !e.seen).count();
    assert_eq!(unread, 2);
    println!("[OK] 邮件验证通过: {}封, 未读{}封", envelopes.len(), unread);
}

// ============================================================
// 测试3: 完整搜索流程
// ============================================================

#[test]
fn test_full_search_flow() {
    use mailbox_core::{
        Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
        SpecialUse,
    };
    use mailbox_storage::MailboxStore;

    let store = MailboxStore::open(":memory:").expect("store 打开");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();

    store
        .insert_account(&Account {
            id: account_id,
            email: "user@example.com".to_owned(),
            display_name: "User".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("创建账户");

    store
        .insert_folder(&Folder {
            id: folder_id,
            account_id,
            name: "INBOX".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        })
        .expect("创建文件夹");

    // 插入邮件并建立索引
    let test_cases = vec![
        ("发票通知：第一季度", "zhangsan@example.com"),
        ("项目进度报告", "lisi@example.com"),
        ("发票已开具", "zhangsan@example.com"),
        ("会议纪要", "wangwu@example.com"),
        ("报销申请发票", "zhangsan@example.com"),
    ];

    for (subject, from_addr) in test_cases {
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
            .expect("插入邮件");

        store
            .index_message_content(
                message_id,
                from_addr,
                "user@example.com",
                subject,
                &format!("{subject} 内容"),
                "",
            )
            .expect("建立索引");
    }

    println!("[OK] 测试数据和索引创建完成");

    // 测试搜索
    let results = store.search_messages("发票").expect("搜索发票");
    assert_eq!(results.len(), 3);
    println!("[OK] 搜索'发票': {}条结果", results.len());

    let results = store.search_messages("项目").expect("搜索项目");
    assert_eq!(results.len(), 1);
    println!("[OK] 搜索'项目': {}条结果", results.len());
}

// ============================================================
// 测试4: 完整邮件操作流程
// ============================================================

fn seed_full_message_fixture() -> (mailbox_storage::MailboxStore, Uuid, Uuid, Uuid) {
    use mailbox_core::{
        Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
        SpecialUse,
    };
    use mailbox_storage::MailboxStore;

    let store = MailboxStore::open(":memory:").expect("store 打开");
    let (account_id, inbox_id, archive_id, message_id) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );

    store
        .insert_account(&Account {
            id: account_id,
            email: "user@example.com".to_owned(),
            display_name: "User".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("创建账户");
    for (id, name, special_use) in [
        (inbox_id, "INBOX", SpecialUse::Inbox),
        (archive_id, "Archive", SpecialUse::Archive),
    ] {
        store
            .insert_folder(&Folder {
                id,
                account_id,
                name: name.to_owned(),
                path: name.to_owned(),
                special_use: Some(special_use),
                subscribed: true,
                parent_id: None,
            })
            .expect("创建文件夹");
    }
    store
        .insert_message_envelope(&MessageEnvelope {
            id: message_id,
            account_id,
            folder_id: inbox_id,
            from: EmailAddress {
                display_name: None,
                address: "test@example.com".to_owned(),
            },
            subject: "测试邮件".to_owned(),
            snippet: "测试内容".to_owned(),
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
        .expect("插入邮件");
    (store, inbox_id, archive_id, message_id)
}

#[test]
fn test_full_message_operations() {
    let (store, inbox_id, archive_id, message_id) = seed_full_message_fixture();
    println!("[OK] 测试邮件创建成功");

    // 1) 标记已读
    store
        .update_message_flags(message_id, Some(true), None)
        .expect("标记已读");
    assert!(store.message_envelope(message_id).expect("获取").seen);
    println!("[OK] 标记已读成功");

    // 2) 标星
    store
        .update_message_flags(message_id, None, Some(true))
        .expect("标星");
    assert!(store.message_envelope(message_id).expect("获取").flagged);
    println!("[OK] 标星成功");

    // 3) 移动到Archive
    store
        .move_message_to_folder(message_id, archive_id)
        .expect("移动邮件");
    assert_eq!(
        store
            .list_message_envelopes_by_folder(inbox_id, 100, 0)
            .expect("INBOX")
            .len(),
        0
    );
    assert_eq!(
        store
            .list_message_envelopes_by_folder(archive_id, 100, 0)
            .expect("Archive")
            .len(),
        1
    );
    println!("[OK] 移动邮件成功");

    // 4) 删除邮件
    store.delete_message(message_id).expect("删除邮件");
    assert_eq!(
        store
            .list_message_envelopes_by_folder(archive_id, 100, 0)
            .expect("Archive")
            .len(),
        0
    );
    println!("[OK] 删除邮件成功");
}
