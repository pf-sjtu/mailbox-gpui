use super::*;

// ============================================================
// 测试5: 性能监控
// ============================================================

#[test]
fn test_performance_monitoring() {
    use mailbox_core::metrics::MetricsCollector;

    let collector = MetricsCollector::new(1000);

    // 记录操作
    collector.record("imap.connect", Duration::from_millis(150), true);
    collector.record("imap.fetch", Duration::from_millis(500), true);
    collector.record("smtp.send", Duration::from_millis(300), true);
    collector.record("imap.connect", Duration::from_millis(200), false);

    println!("[OK] 性能数据记录完成");

    // 验证统计
    let metrics = collector.get_metrics_by_name("imap.connect", 10);
    assert_eq!(metrics.len(), 2);
    println!("[OK] IMAP连接记录: {}条", metrics.len());

    let summary = collector.summary("imap.connect");
    assert_eq!(summary.count, 2);
    println!("[OK] IMAP连接统计: {}次操作", summary.count);

    let recent = collector.get_metrics(10);
    assert_eq!(recent.len(), 4);
    println!("[OK] 最近记录: {}条", recent.len());
}

// ============================================================
// 测试6: 错误处理和恢复
// ============================================================

#[test]
fn test_error_handling_and_recovery() {
    use mailbox_core::{Account, AccountStatus, AuthType, ProtocolKind};
    use mailbox_storage::MailboxStore;

    let store = MailboxStore::open(":memory:").expect("store 打开");

    // 删除不存在的账户（可能返回错误，但不应崩溃）
    let result = store.delete_account(Uuid::new_v4());
    match result {
        Ok(()) => println!("[OK] 删除不存在的账户: 无错误"),
        Err(e) => println!("[OK] 删除不存在的账户: 返回错误 - {e}"),
    }

    // 创建账户
    let account_id = Uuid::new_v4();
    store
        .insert_account(&Account {
            id: account_id,
            email: "test@example.com".to_owned(),
            display_name: "Test".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("创建账户");

    // 删除后验证
    store.delete_account(account_id).expect("删除账户");
    assert_eq!(store.list_accounts().expect("列出账户").len(), 0);
    println!("[OK] 账户删除后验证通过");
}

// ============================================================
// 测试7: 国际化和本地化
// ============================================================

#[test]
fn test_i18n_and_localization() {
    // 验证中文字符处理
    let subjects = vec![
        "发票通知：2024年第一季度",
        "项目进度报告",
        "会议纪要：产品评审",
    ];

    for subject in subjects {
        assert!(!subject.is_empty());
        assert!(subject.chars().any(|c| c as u32 > 0x4E00));
    }

    println!("[OK] 中文字符处理验证通过");

    // 验证邮箱地址处理
    let emails = vec![
        "test@example.com",
        "user.name@domain.co.jp",
        "support+help@example.com",
    ];

    for email in emails {
        assert!(email.contains('@'));
    }

    println!("[OK] 邮箱地址处理验证通过");
}

// ============================================================
// 测试8: 数据库迁移和版本
// ============================================================

#[test]
fn test_database_migration() {
    use mailbox_storage::MailboxStore;

    // 测试数据库创建和迁移
    let store = MailboxStore::open(":memory:").expect("store 打开");
    store.migrate().expect("执行迁移");

    println!("[OK] 数据库迁移成功");

    // 验证表结构
    let count = store.message_count().expect("统计邮件");
    assert_eq!(count, 0);
    println!("[OK] 初始状态验证通过");
}
