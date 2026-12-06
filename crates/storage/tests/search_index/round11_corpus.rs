// 第十轮独立评审的 360 封原样语料及磁盘口径。
use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse,
};
use mailbox_storage::{MailboxStore, SCHEMA_VERSION, SearchAst};
use rusqlite::Connection;
use std::{path::Path, time::Instant};

fn seed(store: &MailboxStore) -> MessageEnvelope {
    let account = Account {
        id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
        email: "account@example.invalid".to_owned(),
        display_name: "Fixture".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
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
            display_name: Some("Alice Chen".to_owned()),
            address: "alice@example.invalid".to_owned(),
        },
        subject: "Notice".to_owned(),
        snippet: String::new(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(1_780_000_000),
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
    sample: &MessageEnvelope,
    no: u128,
    body: &str,
    to: &str,
    attachments: &str,
) {
    let mut message = sample.clone();
    message.id = format!("00000000-0000-0000-0000-{no:012}").parse().unwrap();
    store.insert_message_envelope(&message).unwrap();
    store
        .index_message_content(
            message.id,
            "Alice Chen alice@example.invalid",
            to,
            &message.subject,
            body,
            attachments,
        )
        .unwrap();
}

fn v52(path: &Path) {
    let db = Connection::open(path).unwrap();
    for col in ["subject", "body", "sender", "recipients", "attachment_name"] {
        db.execute(&format!("UPDATE search_index SET {col}=substr({col},1,instr({col},?1)-1) WHERE instr({col},?1)>0"), [" \u{e002} "]).unwrap();
    }
    db.execute_batch(
        "DROP TABLE search_position_gaps; DELETE FROM schema_migrations WHERE version > 52;",
    )
    .unwrap();
}

const ENGLISH: &[&str] = &[
    "Could you check the supplier agreement and flag any outstanding changes before tomorrow's review?",
    "The revised delivery schedule is attached. Please keep the current shipment on hold until we confirm the packing list.",
    "Thanks for the notes. I have updated the decision log, but I still need the final estimate from the operations team.",
    "Please share the agenda with the project leads. They can add questions to the document before the call.",
    "The balance in this statement matches our ledger with one exception. Finance will reconcile that charge this afternoon.",
    "Support confirmed that the original incident is resolved. We will leave the monitoring rule active through Friday.",
    "We expect the new address to take effect next month. Please route invoices to the existing billing contact until then.",
    "I will be away from the office on Thursday. For urgent requests, reach out to our scheduling team or respond directly to this thread.",
    "This notice was generated automatically. View the request in the portal for the full history, attachments and next steps.",
    "The order includes the standard warranty and one spare part. Installation can begin after the inspection report is signed.",
];
const CHINESE: &[&str] = &[
    "请查收更新后的会议纪要，未确认的事项请在周四之前回复，我会在例会上统一核对。",
    "采购订单已经审批通过，供应商预计下周二发货，收件地址和开票信息沿用上一批。",
    "财务已收到本月对账单，其中服务费需要补充合同编号，原付款日期暂时保持不变。",
    "今天的测试结果已上传到项目文件夹，请重点检查重复提交和离线恢复两个场景。",
    "根据客户反馈，我们将演示改到下午，现有会议链接有效，材料可提前发给相关同事。",
    "附件中是上周库存和销售数据，部分门店存在补录，汇总时请使用最新导出的版本。",
    "请确认交接清单中各项操作的负责人，有权限问题可以在工单里补充说明。",
    "这是一封自动发送的通知。请打开工单查看审批历史和处理结果，需要协助请联系我们。",
    "双方已经确认合同中的验收条款，保密协议待盖章后另行发送，预计月底前完成。",
    "临时访问将在三天后失效，文件仍可通过内部知识库查阅，请保存相关项目链接。",
];

fn corpus_body(i: usize) -> String {
    let mut out = format!(
        "Hi team,\nRe: request {} for {}\n",
        4000 + i,
        ["Atlas", "Maple", "Harbour", "Skylark", "Orchard"][i % 5]
    );
    let sections = match i % 20 {
        0 => 54,
        1..=3 => 12,
        4..=9 => 5,
        _ => 2,
    };
    for section in 0..sections {
        let j = (i.wrapping_mul(31) + section * 7 + section / 10) % 10;
        let paragraph = match i % 5 {
            0 | 1 => ENGLISH[j],
            2 | 3 => CHINESE[j],
            _ if section % 2 == 0 => ENGLISH[j],
            _ => CHINESE[j],
        };
        if section == 8 {
            out.push_str("\nOn Tuesday the team wrote:\n");
        }
        if section > 8 && section % 3 == 0 {
            out.push_str("> ");
        }
        out.push_str(paragraph);
        out.push('\n');
    }
    out.push_str(
        [
            "Regards,\nOperations\n",
            "谢谢，\n项目组\n",
            "Best regards,\nAlice\n",
        ][i % 3],
    );
    out
}

fn size(path: &Path, label: &str) {
    let db = Connection::open(path).unwrap();
    db.execute_batch("INSERT INTO search_index(search_index) VALUES('optimize'); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    let mut statement = db.prepare("SELECT name,sum(pgsize) FROM dbstat WHERE name GLOB 'search_index_*' GROUP BY name ORDER BY name").unwrap();
    let parts: Vec<(String, u64)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let bytes = std::fs::metadata(path).unwrap().len();
    let fts: u64 = parts.iter().map(|p| p.1).sum();
    println!("{label}: db_bytes={bytes} fts_bytes={fts} {parts:?}");
}

fn latency(store: &MailboxStore, label: &str, text: &str) {
    let query = SearchAst::parse(text).to_query(2_000_000_000);
    let count = store.count_search_messages(&query).unwrap();
    let mut first = Vec::new();
    let mut next = Vec::new();
    for i in 0..110 {
        let start = Instant::now();
        let page = store
            .search_message_results_after(&query, 24, None)
            .unwrap();
        assert_eq!(page.len(), usize::try_from(count.min(24)).unwrap());
        let first_us = start.elapsed().as_micros();
        if let Some(row) = page.last() {
            let start = Instant::now();
            let more = store
                .search_message_results_after(&query, 24, row.cursor.clone())
                .unwrap();
            let next_us = start.elapsed().as_micros();
            assert_eq!(
                more.len(),
                usize::try_from(count.saturating_sub(24).min(24)).unwrap()
            );
            if i >= 10 {
                next.push(next_us);
            }
        }
        if i >= 10 {
            first.push(first_us);
        }
    }
    first.sort_unstable();
    next.sort_unstable();
    let quantiles = |times: &[u128]| (!times.is_empty()).then(|| (times[50], times[94]));
    println!(
        "{label} {text:?} count={count}, first_us(p50,p95)={:?}, next_us(p50,p95)={:?}",
        quantiles(&first),
        quantiles(&next)
    );
}

#[test]
#[ignore = "隔离语料空间和延迟测量"]
fn round11_storage_and_latency_on_r10_corpus() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("corpus.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let mut sample = seed(&store);
    let mut sizes = Vec::new();
    for i in 1usize..=360 {
        let body = corpus_body(i);
        sizes.push(body.len());
        sample.subject = format!(
            "{} · {}",
            [
                "采购更新",
                "Project review",
                "会议安排",
                "Invoice status",
                "Delivery notice"
            ][i % 5],
            4000 + i
        );
        sample.snippet = body.chars().take(145).collect();
        sample.has_attachment = i.is_multiple_of(4);
        let attachments = match (sample.has_attachment, SCHEMA_VERSION) {
            (true, 53) => "Contract review.pdf 财务对账单.xlsx",
            (true, _) => "Contract review.pdf\x1e财务对账单.xlsx",
            (false, _) => "",
        };
        let recipients = if SCHEMA_VERSION == 53 {
            "Chris chris@example.invalid; team@example.invalid"
        } else {
            "Chris chris@example.invalid\x1eteam@example.invalid"
        };
        add(&store, &sample, i as u128, &body, recipients, attachments);
    }
    sizes.sort_unstable();
    println!(
        "corpus=360 bytes_total={} min={} median={} p90={} max={}",
        sizes.iter().sum::<usize>(),
        sizes[0],
        sizes[180],
        sizes[323],
        sizes[359]
    );
    drop(store);
    let path52 = root.path().join("v52.sqlite");
    if SCHEMA_VERSION == 53 {
        std::fs::copy(&path, &path52).unwrap();
        v52(&path52);
    }
    let version = format!("v{SCHEMA_VERSION}");
    size(&path, &version);
    let store = MailboxStore::open_read_only(&path).unwrap();
    for query in [
        "project",
        "会议",
        "filename:review",
        "project is:unread",
        "project sort:relevance",
        r#""The revised""#,
        r#"project -"The revised""#,
    ] {
        latency(&store, &version, query);
    }
    drop(store);
    if SCHEMA_VERSION == 53 {
        size(&path52, "v52");
        let store = MailboxStore::open_read_only(&path52).unwrap();
        for query in [
            "project",
            "会议",
            "filename:review",
            "project is:unread",
            "project sort:relevance",
        ] {
            latency(&store, "v52", query);
        }
    } else {
        compare_migration(&path, &root.path().join("upgrade.sqlite"));
    }
}

fn compare_migration(current: &Path, source: &Path) {
    std::fs::copy(current, source).unwrap();
    super::legacy_search::rewrite(source, 53);
    size(source, "legacy_v53_same_binary");
    let old = MailboxStore::open_read_only(source).unwrap();
    for query in ["project", "会议", r#""The revised""#] {
        latency(&old, "legacy_v53_same_binary", query);
    }
    drop(old);
    let store = MailboxStore::open(source).unwrap();
    let mut wal_peak = 0;
    let mut writes = Vec::new();
    let wal = source.with_extension("sqlite-wal");
    while let Some(batch) = store.next_search_position_batch(16).unwrap() {
        let cached: Vec<_> = batch
            .messages
            .iter()
            .map(|(id, _)| {
                let i: usize = id[24..].parse().unwrap();
                mailbox_storage::CachedSearchPositions {
                    body: Some(corpus_body(i)),
                    recipients: Some(
                        "Chris chris@example.invalid\x1eteam@example.invalid".to_owned(),
                    ),
                    attachment_names: Some(
                        if i.is_multiple_of(4) {
                            "Contract review.pdf\x1e财务对账单.xlsx"
                        } else {
                            ""
                        }
                        .to_owned(),
                    ),
                }
            })
            .collect();
        let start = Instant::now();
        store.commit_search_position_batch(&batch, &cached).unwrap();
        writes.push(start.elapsed().as_micros());
        wal_peak = wal_peak.max(std::fs::metadata(&wal).map_or(0, |data| data.len()));
    }
    assert!(!store.search_positions_incomplete().unwrap());
    drop(store);
    let db = Connection::open(source).unwrap();
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    let free: u64 = db
        .query_row(
            "SELECT freelist_count * page_size FROM pragma_freelist_count(),pragma_page_size()",
            [],
            |row| row.get(0),
        )
        .unwrap();
    writes.sort_unstable();
    println!(
        "upgrade_v54 raw_db_bytes={} reusable_bytes={free} wal_sample_peak_bytes={wal_peak} batch_write_us(p50,p95,max)=({},{},{})",
        std::fs::metadata(source).unwrap().len(),
        writes[writes.len() / 2],
        writes[writes.len() * 95 / 100],
        writes.last().unwrap()
    );
    drop(db);
    size(source, "upgrade_v54_compacted");
}
