//! 第十一轮独立复评合成语料与第十二轮回收测量。
//! `cargo test -p mailbox-storage --features test-secret-store --test search_index round12_reclaim_corpus -- --ignored --nocapture`

use super::*;
use mailbox_storage::{CachedSearchPositions, DatabaseSpaceOutcome, join_search_values};
use rusqlite::Connection;
use std::{path::Path, time::Instant};

fn seed(store: &MailboxStore) -> MessageEnvelope {
    let account = Account {
        id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
        email: "review@example.invalid".into(),
        display_name: "Review".into(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
        account_id: account.id,
        name: "Inbox".into(),
        path: "INBOX".into(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    MessageEnvelope {
        id: folder.id,
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Mina Torres".into()),
            address: "mina@example.invalid".into(),
        },
        subject: "Dispatch".into(),
        snippet: String::new(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(1_790_000_000),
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

fn add(
    store: &MailboxStore,
    seed: &MessageEnvelope,
    i: usize,
    body: &str,
    to: &str,
    file: &str,
) -> MessageEnvelope {
    let mut msg = seed.clone();
    msg.id = format!("10000000-0000-0000-0000-{i:012}").parse().unwrap();
    msg.date_epoch = msg.date_epoch.map(|when| when + i64::try_from(i).unwrap());
    store.insert_message_envelope(&msg).unwrap();
    store
        .index_message_content(
            msg.id,
            &format!(
                "{} {}",
                msg.from.display_name.as_deref().unwrap(),
                msg.from.address
            ),
            to,
            &msg.subject,
            body,
            file,
        )
        .unwrap();
    msg
}

const REGIONS: &[&str] = &[
    "Riverside",
    "市中心",
    "Lakeside",
    "东区",
    "Peninsula",
    "北区",
    "Harbour",
    "南区",
];
const PROJECTS: &[&str] = &[
    "cold storage",
    "车辆调度",
    "receiving bay",
    "装机验收",
    "supplier renewal",
    "配件交付",
    "payment reconciliation",
    "产线交接",
];
const EN: &[&str] = &[
    "The dispatch lead has acknowledged the change and will update the loading sequence after the safety review.",
    "Please confirm the revised inspection window with the facilities team before sending the approval to accounting.",
    "We received the packing manifest, but the carrier has not yet published a time for the return leg.",
    "The weekly handover is ready for review. Keep the signed version next to the purchase order for reference.",
    "I moved the discussion to Wednesday morning. The previous calendar link remains valid for external attendees.",
    "The local stock count differs by four units. Verify the scanned serials against the worksheet before posting an adjustment.",
];
const ZH: &[&str] = &[
    "到货单已经同步到系统，请仔细核对设备型号与收货签章，剩余两箱由承运商下周补送。",
    "请在周会前确认演示材料和培训人员名单，现场支持由值班同事对接，变更需要邮件确认。",
    "财务复核发现本月费率发生调整，付款申请请补上合同附件和经办人说明。",
    "质检组已完成抽查，具体照片和机台日志在共享文件夹，涉及安全告警的项目先暂停发货。",
    "预约窗口在月底更新，外包人员须重新登记，之前领用的门卡请在离场前归还。",
    "客户希望追加测试环境的巡检记录，运维会在例会后更新数据，并保留原始报告备查。",
];

fn fields(i: usize, mixed: bool) -> (String, String, String) {
    let area = REGIONS[i % REGIONS.len()];
    let project = PROJECTS[(i / 3) % PROJECTS.len()];
    let mut body = format!("{area} / {project} / ticket {}\n", 54801 + i);
    let sections = if mixed {
        match i % 24 {
            0 => 32,
            1..=3 => 11,
            4..=10 => 5,
            _ => 2,
        }
    } else {
        1 + i % 2
    };
    for p in 0..sections {
        let j = (i * 13 + p * 7 + p / 3) % EN.len();
        let line = match i % 5 {
            0 | 1 => EN[j],
            2 | 3 => ZH[j],
            _ if p % 2 == 0 => ZH[j],
            _ => EN[j],
        };
        if p == 5 {
            body.push_str("\nOn the previous shift, the supervisor wrote:\n");
        }
        if p > 5 {
            body.push_str("> ");
        }
        body.push_str(line);
        body.push('\n');
    }
    body.push_str(if i.is_multiple_of(2) {
        "Regards,\nSite operations\n"
    } else {
        "谢谢，\n交付组\n"
    });
    let to = if i.is_multiple_of(4) {
        join_search_values([
            format!("{area} operations <crew{i}@example.invalid>"),
            "Shift coordinator <desk@example.invalid>".into(),
        ])
    } else {
        "Dispatch desk <dispatch@example.invalid>".into()
    };
    let file = if i.is_multiple_of(5) {
        join_search_values([format!("{project} {i}.pdf"), "变更申请.xlsx".into()])
    } else {
        String::new()
    };
    (body, to, file)
}

fn metrics(db: &Connection, path: &Path, state: &str) -> u64 {
    let (pages, free, mode): (u64, u64, u64) = db
        .query_row(
            "SELECT page_count,freelist_count,auto_vacuum FROM
         pragma_page_count(),pragma_freelist_count(),pragma_auto_vacuum()",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    let (busy, _, _): (u64, u64, u64) = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(busy, 0);
    let bytes = std::fs::metadata(path).unwrap().len();
    let wal = std::fs::metadata(path.with_extension("sqlite-wal")).map_or(0, |file| file.len());
    assert_eq!(wal, 0);
    println!(
        "{state} db_bytes={bytes} pages={pages} free_pages={free} wal_bytes={wal} auto_vacuum={mode}"
    );
    bytes
}

fn upgrade(path: &Path, version: u32, mixed: bool) {
    legacy_search::rewrite(path, version);
    let db = Connection::open(path).unwrap();
    db.execute_batch("INSERT INTO search_index(search_index) VALUES('optimize'); VACUUM;")
        .unwrap();
    let old_bytes = metrics(&db, path, &format!("v{version}"));
    let store = MailboxStore::open(path).unwrap();
    let query = parse_advanced_search_syntax("review OR 财务");
    let count = store.count_search_messages(&query).unwrap();
    let migrate = Instant::now();
    let mut batches = 0;
    let db_and_wal_peak = |path: &Path| {
        std::fs::metadata(path).unwrap().len()
            + std::fs::metadata(path.with_extension("sqlite-wal")).map_or(0, |file| file.len())
    };
    let mut peak = db_and_wal_peak(path);
    while let Some(batch) = store.next_search_position_batch(16).unwrap() {
        let originals: Vec<_> = batch
            .messages
            .iter()
            .map(|(id, _)| {
                let (body, recipients, attachment_names) = fields(id[24..].parse().unwrap(), mixed);
                CachedSearchPositions {
                    body: Some(body),
                    recipients: Some(recipients),
                    attachment_names: Some(attachment_names),
                }
            })
            .collect();
        store
            .commit_search_position_batch(&batch, &originals)
            .unwrap();
        peak = peak.max(db_and_wal_peak(path));
        batches += 1;
    }
    assert_eq!(store.count_search_messages(&query).unwrap(), count);
    println!(
        "migration batches={batches} elapsed_ms={} sampled_main_plus_wal_peak_bytes={peak}",
        migrate.elapsed().as_millis()
    );
    metrics(&db, path, "v54_before");
    let started = Instant::now();
    let outcome = store.maintain_database_space(path, || false).unwrap();
    let DatabaseSpaceOutcome::Reclaimed {
        vacuum_elapsed: Some(vacuum_elapsed),
    } = outcome
    else {
        panic!("expected one full vacuum, got {outcome:?}");
    };
    println!(
        "reclaim_elapsed_ms={} vacuum_elapsed_ms={}",
        started.elapsed().as_millis(),
        vacuum_elapsed.as_millis()
    );
    let compacted = metrics(&db, path, "v54_after");
    assert!(
        compacted * 100 <= old_bytes * 105,
        "v{version}={old_bytes}, compacted={compacted}"
    );
    assert_eq!(store.count_search_messages(&query).unwrap(), count);
    assert_eq!(
        db.pragma_query_value(None, "quick_check", |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
}

fn corpus(label: &str, n: usize, mixed: bool, versions: &[u32]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let mut seed = seed(&store);
    let mut lengths = Vec::with_capacity(n);
    for i in 1..=n {
        let (body, recipients, attachments) = fields(i, mixed);
        lengths.push(body.len());
        seed.subject = format!(
            "{} / {} / work order {}",
            REGIONS[i % 8],
            PROJECTS[(i / 3) % 8],
            54801 + i
        );
        seed.snippet = body.chars().take(128).collect();
        seed.has_attachment = !attachments.is_empty();
        add(&store, &seed, i, &body, &recipients, &attachments);
    }
    assert!(store.wal_checkpoint_truncate().unwrap().completed());
    drop(store);
    lengths.sort_unstable();
    println!(
        "{label} N={n} bytes={} min={} p50={} p90={} max={}",
        lengths.iter().sum::<usize>(),
        lengths[0],
        lengths[n / 2],
        lengths[n * 9 / 10],
        lengths[n - 1]
    );
    for version in versions {
        let target = dir.path().join(format!("from{version}.sqlite"));
        std::fs::copy(&path, &target).unwrap();
        upgrade(&target, *version, mixed);
    }
}

#[test]
#[ignore = "显式运行的合成库迁移与 VACUUM 测量"]
fn round12_reclaim_corpus() {
    corpus("mixed", 720, true, &[52, 53]);
    corpus("short", 720, false, &[52, 53]);
    if std::env::var_os("MAILBOX_ROUND12_SMALL_ONLY").is_none() {
        corpus("mixed-large", 50_000, true, &[52]);
    }
}
