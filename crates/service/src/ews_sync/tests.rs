use super::*;

#[test]
fn exchange_preview_omits_cid_and_image_alt_placeholders() {
    use super::items::normalize_ews_preview;

    assert_eq!(
        normalize_ews_preview("[CID:image003.png@example.test] [image: cid:logo] 中文 通知"),
        "中文 通知"
    );
    assert_eq!(normalize_ews_preview("[cid:logo] ����"), "");
    assert_eq!(
        normalize_ews_preview("[通知] 会议 [image:logo.png]"),
        "[通知] 会议"
    );
}

#[test]
fn exchange_preview_backfills_current_empty_item_and_keeps_existing_body_index() {
    let store = MailboxStore::open(":memory:").unwrap();
    let mut account = crate::tests::account_for_test("exchange@example.test");
    account.protocol = mailbox_core::ProtocolKind::Exchange;
    let folder = crate::tests::folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let mut item = EwsItem {
        item_id: "old-preview-id".to_owned(),
        subject: "Original subject".to_owned(),
        ..EwsItem::default()
    };
    assert!(upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap());
    let id = MailboxStore::initial_ews_message_id(account.id, &item.item_id);
    store.set_ews_item_id(id, "new-preview-id").unwrap();
    item.preview = Some("stalecontent".to_owned());
    assert!(!upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap());
    assert!(store.message_envelope(id).unwrap().snippet.is_empty());

    item.item_id = "new-preview-id".to_owned();
    item.preview = Some("  currentcontent \n text\t尾部 ".to_owned());
    assert!(!upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap());
    assert_eq!(
        store.message_envelope(id).unwrap().snippet,
        "currentcontent text 尾部"
    );
    assert_eq!(store.search_messages("currentcontent").unwrap(), [id]);
    item.preview = Some("replacement".to_owned());
    upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap();
    assert_eq!(
        store.message_envelope(id).unwrap().snippet,
        "currentcontent text 尾部"
    );

    item.item_id = "existing-with-full-index".to_owned();
    item.preview = None;
    upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap();
    let full_id = MailboxStore::initial_ews_message_id(account.id, &item.item_id);
    store
        .index_message_content(
            full_id,
            "",
            "priorrecipient",
            "subject",
            "fullcontent",
            "priorattachment",
        )
        .unwrap();
    item.preview = Some("中".repeat(220));
    upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap();
    assert_eq!(
        store
            .message_envelope(full_id)
            .unwrap()
            .snippet
            .chars()
            .count(),
        160
    );
    for term in ["fullcontent", "priorrecipient", "priorattachment"] {
        assert_eq!(store.search_messages(term).unwrap(), [full_id]);
    }

    item.item_id = "new-with-preview".to_owned();
    item.preview = Some("firstdelivery".to_owned());
    assert!(upsert_ews_item_with_delivery(&store, account.id, folder.id, &item, false).unwrap());
    let new_id = MailboxStore::initial_ews_message_id(account.id, &item.item_id);
    assert_eq!(
        store.message_envelope(new_id).unwrap().snippet,
        "firstdelivery"
    );
    assert_eq!(store.search_messages("firstdelivery").unwrap(), [new_id]);
}

#[test]
fn exchange_sync_updates_moved_item_without_overwriting_cached_body() {
    use mailbox_backends::ews::EwsFolderChange;

    let store = MailboxStore::open(":memory:").unwrap();
    let mut account = crate::tests::account_for_test("exchange@example.test");
    account.protocol = mailbox_core::ProtocolKind::Exchange;
    let folder = crate::tests::folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let original = EwsItem {
        item_id: "old-id".to_owned(),
        from: "sender@example.test".to_owned(),
        subject: "example".to_owned(),
        ..EwsItem::default()
    };
    let local_id = MailboxStore::initial_ews_message_id(account.id, &original.item_id);
    assert!(
        upsert_ews_item_with_delivery(&store, account.id, folder.id, &original, false).unwrap()
    );
    store
        .set_message_body_ref(local_id, "messages/cached.eml")
        .unwrap();
    store.set_ews_item_id(local_id, "moved-id").unwrap();

    let moved = EwsItem {
        item_id: "moved-id".to_owned(),
        ..original.clone()
    };
    let counts = pages::apply_changes(
        &store,
        account.id,
        folder.id,
        vec![
            EwsFolderChange::Upsert(original),
            EwsFolderChange::Delete("old-id".to_owned()),
            EwsFolderChange::Upsert(moved),
            EwsFolderChange::ReadFlag {
                item_id: "moved-id".to_owned(),
                is_read: true,
            },
        ],
        false,
    )
    .unwrap();
    assert_eq!(counts.0, 0);
    assert!(store.message_envelope(local_id).unwrap().seen);
    assert_eq!(
        store.ews_item_id(local_id).unwrap().as_deref(),
        Some("moved-id")
    );
    assert_eq!(
        store.message_body_ref(local_id).unwrap().as_deref(),
        Some("messages/cached.eml")
    );
}

#[test]
fn parse_ews_datetime_epoch_unix_not_year_zero() {
    // 回归：旧实现 y*365+… 会把 2026 显示成 ~3996 年
    let epoch = parse_ews_datetime_epoch("2026-07-09T15:56:44Z").expect("parse");
    assert!(
        (1_700_000_000..2_000_000_000).contains(&epoch),
        "expected unix-range epoch, got {epoch}"
    );
    // 2026-07-09T15:56:44Z = 1783612604
    assert_eq!(epoch, 1_783_612_604);
    // 旧公式对照：不得再用
    let legacy_days = 2026 * 365 + (2026 / 4) - (2026 / 100) + (2026 / 400) + (7 - 1) * 30 + 9;
    let legacy = i64::from(legacy_days) * 86_400 + 15 * 3600 + 56 * 60 + 44;
    assert_ne!(epoch, legacy);
    assert!(is_implausible_mail_epoch(legacy));
    assert!(!is_implausible_mail_epoch(epoch));
}

#[test]
fn parse_ews_datetime_epoch_fractional_and_offset_time() {
    let a = parse_ews_datetime_epoch("2026-07-09T15:56:44.123Z").unwrap();
    let b = parse_ews_datetime_epoch("2026-07-09T15:56:44+08:00").unwrap();
    assert_eq!(a, 1_783_612_604);
    assert_eq!(b, a - 8 * 3_600);
}

#[test]
fn is_implausible_detects_legacy_3996_epoch() {
    let legacy = 63_950_745_404_i64;
    assert!(is_implausible_mail_epoch(legacy));
    assert!(!is_implausible_mail_epoch(1_783_612_604));
    assert!(is_implausible_mail_epoch(-1));
}

#[test]
fn ews_item_id_and_move_target_from_local_path() {
    assert_eq!(
        ews_item_id_from_body_ref("ews-item:AAMk.123"),
        Some("AAMk.123")
    );
    assert!(ews_item_id_from_body_ref("blob://x").is_none());
    assert_eq!(
        ews_move_target_from_folder_path("inbox").unwrap(),
        (Some("inbox".to_owned()), None)
    );
    assert_eq!(
        ews_move_target_from_folder_path("junkemail").unwrap(),
        (Some("junkemail".to_owned()), None)
    );
    assert_eq!(
        ews_move_target_from_folder_path("ews:AAMkFolder").unwrap(),
        (None, Some("AAMkFolder".to_owned()))
    );
    assert!(ews_move_target_from_folder_path("Projects/Q1").is_err());
}

#[test]
fn ews_auth_oauth_uses_bearer_and_password_uses_basic() {
    let bearer = ews_auth_from_resolved(
        "user@contoso.com".to_owned(),
        crate::sync_commands::ResolvedImapCredentials {
            secret: "tok".to_owned(),
            secret_kind: ImapAuthKind::OAuthAccessToken,
        },
    )
    .expect("bearer");
    assert!(matches!(bearer, EwsAuth::Bearer { .. }));
    let basic = ews_auth_from_resolved(
        "user@contoso.com".to_owned(),
        crate::sync_commands::ResolvedImapCredentials {
            secret: "pw".to_owned(),
            secret_kind: ImapAuthKind::Password,
        },
    )
    .expect("basic");
    assert!(matches!(basic, EwsAuth::Basic { .. }));
    assert!(
        ews_auth_from_resolved(
            "u".to_owned(),
            crate::sync_commands::ResolvedImapCredentials {
                secret: String::new(),
                secret_kind: ImapAuthKind::OAuthAccessToken,
            },
        )
        .is_err()
    );
}
