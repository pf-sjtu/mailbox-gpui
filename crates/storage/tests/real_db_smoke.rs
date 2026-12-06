//! 针对真实用户数据库的只读冒烟测试(env 门控,默认 `#[ignore]`)。
//!
//! 用法:把真实库**副本**路径放进环境变量再跑(切勿直接指向正在使用的库):
//! ```text
//! MAILBOX_REAL_DB=tmp/real.sqlite \
//!   cargo test -p mailbox-storage --test real_db_smoke -- --ignored --nocapture
//! ```
//! 输入必须是静止副本。测试会再次复制输入，只在独立临时文件上运行
//! `migrate()` 和真实读取路径，并仅打印聚合计数。

use mailbox_core::AppPaths;
use mailbox_storage::MailboxStore;

#[test]
#[ignore = "需 MAILBOX_REAL_DB 指向真实库副本"]
fn real_db_read_paths_smoke() {
    let requested =
        std::env::var_os("MAILBOX_REAL_DB").expect("请设置 MAILBOX_REAL_DB 指向真实库副本");
    let path = std::fs::canonicalize(requested).expect("数据库副本必须存在");
    assert!(path.is_file(), "数据库副本必须是文件");
    if let Ok(default_paths) = AppPaths::default_paths()
        && let Ok(active) = std::fs::canonicalize(default_paths.database_file())
    {
        assert_ne!(path, active, "只允许测试真实数据库副本");
    }

    let isolated = tempfile::tempdir().expect("创建独立迁移目录");
    let paths = copy_database_fixture(&path, isolated.path());
    let prior = MailboxStore::open_app_database_read_only(&paths)
        .expect("以只读模式打开数据库副本")
        .schema_version()
        .expect("读取升级前的 schema");
    let store = MailboxStore::open_app_database(&paths).expect("打开数据库副本并执行必要迁移");
    println!(
        "数据库版本: {prior} → {}",
        store.schema_version().expect("读取升级后的 schema")
    );
    assert!(store.is_schema_current().expect("迁移后 schema 可读"));

    let accounts = store.list_accounts().expect("list_accounts");
    println!("账户数: {}", accounts.len());
    assert!(!accounts.is_empty(), "真实库应至少有 1 个账户");

    let mut total_unread = 0u32;
    let mut total_folders = 0usize;
    for account in &accounts {
        let folders = store.list_folders(account.id).expect("list_folders");
        total_folders += folders.len();
        let unread = store.unread_counts_by_account(account.id).expect("unread");
        let account_unread: u32 = unread.iter().map(|(_, count)| *count).sum();
        total_unread += account_unread;
    }
    println!("文件夹总数: {total_folders}  未读总数: {total_unread}");

    // 统一收件箱聚合(分页第一页),验证特殊用途归一化后能聚合历史收件箱。
    let inbox = store
        .list_unified_inbox_envelopes(2000, 0)
        .expect("list_unified_inbox_envelopes");
    let with_date = inbox.iter().filter(|m| m.date_epoch.is_some()).count();
    println!(
        "统一收件箱信封: {}  其中带日期(date_epoch): {}",
        inbox.len(),
        with_date
    );
    assert!(!inbox.is_empty(), "真实库统一收件箱应非空");
}

fn copy_database_fixture(source: &std::path::Path, isolated: &std::path::Path) -> AppPaths {
    let paths = AppPaths::from_config_dir(isolated);
    std::fs::copy(source, paths.database_file()).expect("复制数据库前不打开输入库");
    let mut wal = source.as_os_str().to_owned();
    wal.push("-wal");
    let wal = std::path::Path::new(&wal);
    if wal.is_file() {
        std::fs::copy(wal, isolated.join("mailbox.sqlite-wal")).expect("复制静止 WAL");
    }
    let settings = source.with_file_name("settings.json");
    if source
        .file_name()
        .is_some_and(|name| name == "mailbox.sqlite")
        && settings.is_file()
    {
        std::fs::copy(settings, paths.settings_file()).expect("复制数据库口径设置");
    }
    paths
}
