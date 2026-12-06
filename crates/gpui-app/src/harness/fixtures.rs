//! 视觉回归用合成资料。地址和远图统一使用保留域名。

use mailbox_core::{
    Account, AccountStatus, AppConfig, AppPaths, AuthType, CategoryBucket, CategorySource,
    ConditionField, ConditionOp, Contact, ContactEmail, ContactEmailKind, ContactRecord,
    ContactSource, EmailAddress, Folder, Identity, MailRule, MessageEnvelope, NotificationSettings,
    ProtocolKind, RuleAction, RuleActionKind, RuleCondition, RuleMatchKind, SpecialUse, SubKind,
    SyncPreferences, ThemePreferenceDto,
};
use mailbox_service::ui_harness::{BlobStore, MailboxStore};
use std::{error::Error, fs};
use uuid::Uuid;

#[path = "charset.rs"]
mod charset;

pub(super) use charset::CHARSET_MAIL;

const ACCOUNTS: [(&str, &str, ProtocolKind); 5] = [
    (
        "Studio",
        "studio@papertrail.invalid",
        ProtocolKind::ImapSmtp,
    ),
    (
        "山岚设计",
        "design@mountain.invalid",
        ProtocolKind::Exchange,
    ),
    ("Personal", "hello@maple.invalid", ProtocolKind::ImapSmtp),
    (
        "archive@postbox.invalid",
        "archive@postbox.invalid",
        ProtocolKind::Pop3Smtp,
    ),
    (
        "Dispatch",
        "dispatch@harbor.invalid",
        ProtocolKind::ImapSmtp,
    ),
];
const STANDARD: [(&str, SpecialUse); 6] = [
    ("Inbox", SpecialUse::Inbox),
    ("Sent", SpecialUse::Sent),
    ("Drafts", SpecialUse::Drafts),
    ("Trash", SpecialUse::Trash),
    ("Junk", SpecialUse::Junk),
    ("Archive", SpecialUse::Archive),
];
const SENDERS: [(&str, &str); 5] = [
    ("Field Notes", "notes@field.invalid"),
    ("Morgan Chen", "morgan@studio.invalid"),
    ("Riley Smith", "riley@trail.invalid"),
    ("林夏", "lin@mountain.invalid"),
    ("Parcel Desk", "parcel@harbor.invalid"),
];
const SUBJECTS: [&str; 12] = [
    "The January edition · Places worth slowing down for",
    "Re: Handover notes for the January production calendar",
    "Your order is ready to collect from the harbour desk before the Friday evening deadline",
    "请确认一月设计稿，附修订清单与交付时间安排",
    "Your sign-in code is 419 286",
    "Final review requested for the quarterly planning deck, regional forecast assumptions, and revised timeline before the Tuesday call",
    "Invoice and payment confirmation",
    "Tuesday catch-up and meeting notes",
    "A quick note before the holidays",
    "Project update: review comments resolved",
    "Your December statement is available",
    "Schedule change for Friday's workshop",
];
const HTML: &str = r##"<!doctype html><html><body>
<div style="display:none;visibility:hidden;max-height:0">Hidden preheader: offer details and tracking.</div>
<table role="presentation" width="600" bgcolor="#f2ece1"><tr><td style="padding:32px">
<h1>Field Notes</h1><p>THE JANUARY EDITION</p>
<h2>Places worth slowing down for</h2>
<p>Start the year with three quiet walks, a short reading list, and an invitation to make more room for the small things.</p>
<table role="presentation"><tr><td><strong>01 · The winter path</strong></td><td>Estuary walks and a thermos of tea</td></tr>
<tr><td><strong>02 · Books to keep</strong></td><td>Four recommendations from our team</td></tr></table>
<p><a href="https://field.invalid/january">Read the January edition</a></p>
<p>Until next month,<br>The Field Notes team</p></td></tr></table></body></html>"##;
const REMOTE_HTML: &str = r#"<html><body><h1>Your order is ready</h1>
<p>Collect parcel #5812 from the harbour desk before Friday at 18:00.</p>
<img src="https://parcel.invalid/map.png" alt="Collection desk map" width="440" height="175">
<p>Bring a photo ID and the order confirmation. For accessibility assistance ask at the south entrance.</p>
<img src="https://parcel.invalid/pixel.png" width="1" height="1" alt=""></body></html>"#;
const PLAIN: &str = "Hi team,\n\nThe production calendar is ready for a final review. Please check the owners on each milestone and send any corrections by Thursday.\n\n1. Proofs go to the print team on Monday.\n2. The studio checks the colour samples on Wednesday.\n3. Customer support gets the final notes before launch.\n\nThe estimated delivery windows are still the same. We have included a separate checkpoint for press approval to leave room for a second proof.\n\nThanks,\nMorgan\n\nOn 31 December, Riley wrote:\n> Could you move the proof review to Monday?\n> The original slot conflicts with our logistics briefing.\n> Please also keep the notes from the previous review.\n> I will confirm the remaining dates when the proofs arrive.\n";

pub(super) const MARKETING: Uuid = message_id(0, 0);
pub(super) const PLAIN_MAIL: Uuid = message_id(0, 1);
pub(super) const OTHER_ACCOUNT_MAIL: Uuid = message_id(1, 0);
pub(super) const REMOTE: Uuid = message_id(0, 2);
pub(super) const ATTACHMENT_MAIL: Uuid = message_id(0, 3);
pub(super) const LONG_FIND: Uuid = message_id(0, 7);
pub(super) const DRAFTS: Uuid = folder_id(0, 2);
pub(super) const INBOX: Uuid = folder_id(0, 0);
pub(super) const LOCAL_DROP: Uuid = folder_id(0, 6);
pub(super) const SERVER_DROP: Uuid = folder_id(0, 5);
pub(super) const TRASH: Uuid = folder_id(0, 3);
pub(super) const DOT_CHILD: Uuid = folder_id(0, 12);
pub(super) const LITERAL_DOT_PEER: Uuid = folder_id(0, 13);
pub(super) const SEARCH_BOUNDARY: Uuid = Uuid::from_u128(0x73_000);
pub(super) const UNCONFIRMED_TRASH: Uuid = folder_id(0, 11);
pub(super) const ORDINARY_TRASH: Uuid = folder_id(0, 9);
pub(super) const ORDINARY_JUNK: Uuid = folder_id(0, 10);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const fn account_id(account: u8) -> Uuid {
    Uuid::from_u128(0x1000 + account as u128)
}

const fn folder_id(account: u8, folder: u8) -> Uuid {
    Uuid::from_u128(0x2000 + account as u128 * 16 + folder as u128)
}

const fn message_id(account: u8, index: u8) -> Uuid {
    Uuid::from_u128(0x3000 + account as u128 * 16 + index as u128)
}

#[allow(clippy::too_many_lines, reason = "共享快照按合成资料的落盘顺序准备")]
pub(super) fn seed(paths: &AppPaths, scenario: super::Scenario) -> Result<()> {
    let dark = scenario.dark;
    let compact = scenario.compact;
    let english = scenario.locale == crate::i18n::Locale::EnUs;
    let config = AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        notifications: Some(NotificationSettings {
            system_enabled: false,
            sound_enabled: false,
        }),
        theme: Some(ThemePreferenceDto {
            palette: "sand_graphite".into(),
            mode: if dark { "dark" } else { "light" }.into(),
        }),
        ..AppConfig::default()
    };
    config.save_to_paths(paths)?;
    let preferences = paths.config_dir().join("native-ui.json");
    if scenario.id.starts_with("audit-tools-restored") {
        let prior = std::env::var_os("MAILBOX_UI_REVIEW_PIN_SNAPSHOT")
            .ok_or("重启截图需要上一个隔离夹具生成的偏好文件")?;
        fs::copy(prior, &preferences)?;
    } else {
        fs::write(
            preferences,
            serde_json::to_vec(&serde_json::json!({
                "compact": compact,
                "language": if english { "en-US" } else { "zh-CN" },
            }))?,
        )?;
    }
    let store = MailboxStore::open_app_database(paths)?;
    let blobs = BlobStore::open(paths.blob_dir())?;
    for index in 0_u8..5 {
        let (name, address, protocol) = ACCOUNTS[usize::from(index)];
        let account = Account {
            id: account_id(index),
            email: address.into(),
            display_name: name.into(),
            protocol,
            auth_type: AuthType::Password,
            status: AccountStatus::Active,
        };
        store.insert_account(&account)?;
        store.insert_identity(&Identity {
            id: Uuid::from_u128(0x5000 + u128::from(index)),
            account_id: account.id,
            display_name: account.display_name.clone(),
            reply_to: None,
            signature_id: None,
            is_default: true,
        })?;
        let dot_hierarchy = index == 0
            && (scenario.id.starts_with("dot-hierarchy")
                || scenario.id.starts_with("drag-hierarchy"));
        seed_folders(&store, index, dot_hierarchy)?;
        for row in 0_u8..12 {
            if index == 1 && row == 0 && scenario.id.starts_with("reader-charset") {
                charset::seed(
                    &store,
                    &blobs,
                    &account,
                    scenario.id == "reader-charset-refetch",
                )?;
                continue;
            }
            seed_message(
                &store,
                &blobs,
                &account,
                index,
                row,
                scenario.id.starts_with("list-empty-snippet"),
            )?;
        }
        if scenario.id.trim_end_matches("-dark") != "workspace-rules-empty" {
            seed_rules(
                &store,
                &account,
                index,
                scenario.id.starts_with("b4-rule-menu"),
            )?;
        }
    }
    if scenario.id == "drag-messages-commit" {
        store.upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
            folder_id: LOCAL_DROP,
            local_only: true,
            ..mailbox_core::FolderLocalMeta::default()
        })?;
    }
    if matches!(
        scenario.id,
        "drag-messages-rejected" | "drag-messages-unknown"
    ) {
        seed_remote_move_coordinates(&store)?;
    }
    seed_unconfirmed_trash(&store, scenario.id)?;
    if scenario.id.starts_with("dot-hierarchy") || scenario.id.starts_with("drag-hierarchy") {
        seed_dot_hierarchy(&store, scenario.id)?;
    }
    if scenario.id.starts_with("search-filtered") || scenario.id.starts_with("search-legacy-sort") {
        seed_search_boundary(&store)?;
    }
    seed_vip(&store)?;
    super::audit::seed_workspaces(&store, scenario, account_id(0), account_id(1))?;
    store.upsert_message_ai_summary(
        REMOTE,
        "包裹已送达港湾服务台，请在周五 18:00 前凭证件领取。邮件中包含外部图片。",
        3,
        Some("fixture"),
        false,
        1_767_225_600,
    )?;
    seed_draft()?;
    super::b3::seed(&store, scenario, account_id(0), account_id(1))?;
    super::b4::seed(&store, scenario, account_id(0), account_id(1))?;
    Ok(())
}

fn seed_dot_hierarchy(store: &MailboxStore, id: &str) -> Result<()> {
    let account_id = account_id(0);
    let mut folders = store.list_remote_folders(account_id)?;
    folders.push(Folder {
        id: DOT_CHILD,
        account_id,
        name: "Review".into(),
        path: "Projects.Review".into(),
        subscribed: true,
        parent_id: Some(folder_id(0, 7)),
        special_use: None,
    });
    folders.push(Folder {
        id: LITERAL_DOT_PEER,
        account_id,
        name: "Reports.2024".into(),
        path: "Reports.2024".into(),
        subscribed: true,
        parent_id: None,
        special_use: None,
    });
    let entries = folders
        .into_iter()
        .filter(|folder| !(id.starts_with("drag-hierarchy-missing") && folder.id == LOCAL_DROP))
        .map(|folder| {
            let delimiter = if folder.id == DOT_CHILD
                || folder.path == "Projects"
                || folder.path.starts_with("Projects.")
            {
                '.'
            } else {
                '/'
            };
            (folder, Some(delimiter))
        })
        .collect::<Vec<_>>();
    store.persist_imap_folder_discovery(account_id, &entries)?;
    Ok(())
}

fn seed_search_boundary(store: &MailboxStore) -> Result<()> {
    let mut envelope = store.message_envelope(PLAIN_MAIL)?;
    for index in 0..=80_u64 {
        envelope.id = Uuid::from_u128(SEARCH_BOUNDARY.as_u128() + u128::from(index));
        envelope.subject = if index == 0 {
            "Boundary review · Starred follow-up".to_owned()
        } else {
            format!("Boundary review · Update {index}")
        };
        envelope.date_epoch = Some(1_767_200_000 + i64::try_from(index)? * 60);
        envelope.flagged = index == 0;
        store.insert_message_envelope(&envelope)?;
    }
    Ok(())
}

fn seed_unconfirmed_trash(store: &MailboxStore, scene: &str) -> Result<()> {
    if scene.starts_with("menu-empty-unconfirmed") || scene.starts_with("empty-role-confirm") {
        let id = UNCONFIRMED_TRASH;
        let account = account_id(0);
        store.insert_folder(&Folder {
            id,
            account_id: account,
            name: "Deleted Items".into(),
            path: "Deleted Items".into(),
            special_use: None,
            subscribed: true,
            parent_id: None,
        })?;
        store.upsert_imap_folder_state(
            account,
            &mailbox_core::ImapFolderState {
                folder_id: id,
                uid_validity: Some(41),
                uid_next: None,
                highest_modseq: None,
                cursor_json: "{}".to_owned(),
                error_json: None,
            },
        )?;
    }
    Ok(())
}

fn seed_remote_move_coordinates(store: &MailboxStore) -> Result<()> {
    let account_id = account_id(0);
    store.upsert_imap_folder_state(
        account_id,
        &mailbox_core::ImapFolderState {
            folder_id: INBOX,
            uid_validity: Some(41),
            uid_next: Some(4),
            highest_modseq: None,
            cursor_json: "{}".to_owned(),
            error_json: None,
        },
    )?;
    for (uid, message_id) in [(1, MARKETING), (2, PLAIN_MAIL), (3, REMOTE)] {
        store.upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
            account_id,
            folder_id: INBOX,
            message_id,
            uid_validity: 41,
            uid,
        })?;
    }
    Ok(())
}

fn seed_vip(store: &MailboxStore) -> Result<()> {
    let id = Uuid::from_u128(0x6000);
    let (name, address) = SENDERS[1];
    store.upsert_contact(&ContactRecord {
        contact: Contact {
            id,
            account_id: account_id(0),
            display_name: name.into(),
            family_name: None,
            given_name: None,
            sort_key: name.into(),
            source: ContactSource::Manual,
            organization: None,
            title: None,
            notes: None,
            vip: true,
            is_deleted: false,
            rev: 0,
        },
        emails: vec![ContactEmail {
            id: Uuid::from_u128(0x7000),
            contact_id: id,
            address: address.into(),
            kind: ContactEmailKind::Work,
            is_primary: true,
        }],
        phones: Vec::new(),
    })?;
    Ok(())
}

fn seed_folders(store: &MailboxStore, account: u8, dot_hierarchy: bool) -> Result<()> {
    for (index, (name, special)) in (0_u8..).zip(STANDARD) {
        let folder = Folder {
            id: folder_id(account, index),
            account_id: account_id(account),
            name: name.into(),
            path: name.into(),
            special_use: Some(special),
            subscribed: true,
            parent_id: None,
        };
        store.insert_folder(&folder)?;
        store.set_protocol_folder_sync_state(
            folder.account_id,
            folder.id,
            "imap_server_folder_role",
            &format!("{}:{}", special.as_str(), folder.path),
        )?;
    }
    for (index, name, path, parent_id) in [
        (6, "Reports", "Reports", None),
        (7, "Projects", "Projects", None),
        (
            8,
            "Reports",
            "Projects/Reports",
            Some(folder_id(account, 7)),
        ),
        (9, "Trash", "Projects/Trash", Some(folder_id(account, 7))),
        (10, "Junk", "Reports/Junk", Some(folder_id(account, 6))),
    ] {
        let path = if dot_hierarchy && path.starts_with("Projects/") {
            path.replace('/', ".")
        } else {
            path.into()
        };
        store.insert_folder(&Folder {
            id: folder_id(account, index),
            account_id: account_id(account),
            name: name.into(),
            path,
            special_use: None,
            subscribed: true,
            parent_id,
        })?;
    }
    Ok(())
}

fn seed_message(
    store: &MailboxStore,
    blobs: &BlobStore,
    account: &Account,
    index: u8,
    row: u8,
    empty_preview: bool,
) -> Result<()> {
    let id = message_id(index, row);
    let sample = if index == 0 {
        row
    } else {
        (row + index + 2) % 12
    };
    let (sender, address) = SENDERS[usize::from(row % 5)];
    let subject = SUBJECTS[usize::from(sample)];
    let snippet = match sample {
        0 => "Three quiet walks, a reading list, and an invitation to slow down.",
        1 => "The production calendar is ready for a final review.",
        2 => "Collect parcel #5812 from the harbour desk by Friday at 18:00.",
        3 => "请检查附件里的时间安排，周四之前反馈。",
        4 => "Enter 419 286 to complete your sign-in. It expires in 10 minutes.",
        _ => "A few updates and the remaining actions for your review.",
    };
    let date = 1_767_269_400_i64 - i64::from(row) * 10_800 - i64::from(index) * 129_600;
    let has_attachment = matches!(sample, 2 | 3 | 6);
    let envelope = MessageEnvelope {
        id,
        account_id: account.id,
        folder_id: folder_id(index, 0),
        from: EmailAddress {
            address: address.into(),
            display_name: Some(sender.into()),
        },
        subject: subject.into(),
        snippet: if empty_preview {
            String::new()
        } else {
            snippet.into()
        },
        seen: row % 3 == 1,
        flagged: matches!(sample, 1 | 5),
        pinned: false,
        has_attachment,
        date_epoch: Some(date),
        thread_id: None,
        rfc_message_id: Some(format!("<{id}@papertrail.invalid>")),
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store.insert_message_envelope(&envelope)?;
    if has_attachment && empty_preview {
        store.insert_attachment_metadata(id, "review.txt", "text/plain", "", false, None, 16)?;
    }
    let (bucket, kind, code) = match sample {
        0 => (CategoryBucket::Newsletter, None, None),
        2 => (CategoryBucket::Transactional, Some(SubKind::Shipping), None),
        4 => (
            CategoryBucket::Transactional,
            Some(SubKind::Otp),
            Some("419286"),
        ),
        6 => (CategoryBucket::Transactional, Some(SubKind::Bill), None),
        5 => (CategoryBucket::Action, None, None),
        _ => (CategoryBucket::Priority, None, None),
    };
    store.merge_message_classification(id, bucket, kind, code, CategorySource::L0, false)?;
    let mime = match sample {
        0 => format!("Content-Type: text/html; charset=utf-8\r\n\r\n{HTML}"),
        1 => format!("Content-Type: text/plain; charset=utf-8\r\n\r\n{PLAIN}"),
        2 => format!(
            "Content-Type: multipart/mixed; boundary=fixture\r\n\r\n--fixture\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{REMOTE_HTML}\r\n--fixture\r\nContent-Type: text/plain; name=pickup.txt\r\nContent-Disposition: attachment; filename=pickup.txt\r\n\r\nPickup instructions\r\n--fixture--\r\n"
        ),
        7 if id == LONG_FIND => format!(
            "Content-Type: text/html; charset=utf-8\r\n\r\n<p>First waypoint. {} Final waypoint is at the far end of the harbour.</p>",
            "Walk past the old warehouses, cross the stone footbridge, then follow the water. "
                .repeat(35)
        ),
        _ if has_attachment => format!(
            "Content-Type: multipart/mixed; boundary=fixture\r\n\r\n--fixture\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{snippet}\r\n--fixture\r\nContent-Type: text/plain; name=review.txt\r\nContent-Disposition: attachment; filename=review.txt\r\n\r\nReview fixture\r\n--fixture--\r\n"
        ),
        _ => format!("Content-Type: text/plain; charset=utf-8\r\n\r\n{snippet}"),
    };
    let raw = format!(
        "From: {address}\r\nTo: {}\r\nMIME-Version: 1.0\r\n{mime}",
        account.email
    );
    let body_ref = blobs.put_message_body(id, raw.as_bytes())?;
    store.set_message_body_ref(id, &body_ref)?;
    Ok(())
}

fn seed_rules(
    store: &MailboxStore,
    account: &Account,
    index: u8,
    disabled_only: bool,
) -> Result<()> {
    let rows = [
        (
            "收件箱简报归档",
            "Briefing",
            RuleActionKind::MoveToFolder,
            "Archive",
        ),
        ("账单添加星标", "Invoice", RuleActionKind::Flag, ""),
        (
            "项目邮件标记",
            "Project",
            RuleActionKind::AddLabel,
            "Project",
        ),
    ];
    for (offset, (name, subject, kind, argument)) in (0_u8..).zip(rows) {
        if disabled_only && offset != 2 {
            continue;
        }
        store.upsert_mail_rule(&MailRule {
            id: Uuid::from_u128(0x4000 + u128::from(index) * 16 + u128::from(offset)),
            account_id: account.id,
            name: name.into(),
            enabled: offset != 2,
            priority: i64::from(offset),
            match_kind: RuleMatchKind::All,
            conditions: vec![RuleCondition {
                field: ConditionField::Subject,
                op: ConditionOp::Contains,
                value: subject.into(),
            }],
            actions: vec![RuleAction {
                kind,
                argument: argument.into(),
            }],
            stop_after_match: false,
        })?;
    }
    Ok(())
}

fn seed_draft() -> Result<()> {
    let draft = serde_json::from_value(serde_json::json!({
        "account_id": account_id(0),
        "to": [{"address":"riley@trail.invalid"}],
        "cc": [{"address":"morgan@studio.invalid"}],
        "bcc": [],
        "subject": "一月项目交付确认",
        "text_body": "Riley，您好！\n\n附件是本周的交付清单。请确认印刷校样和周四审阅时间。\n\n谢谢！",
        "attachments": [{"filename":"January-deliverables.txt", "mime_type":"text/plain", "content_base64":"UmV2aWV3IGZpeHR1cmU="}],
    }))?;
    mailbox_service::message::compose_save_draft(draft)?;
    Ok(())
}
