use super::*;
use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse,
};

#[test]
fn jmap_remote_role_requires_explicit_assignment_before_local_cleanup() {
    let store = MailboxStore::open(":memory:").unwrap();
    let mut account = crate::tests::account_for_test("jmap@example.test");
    account.protocol = ProtocolKind::Jmap;
    store.insert_account(&account).unwrap();
    let mut folder = crate::tests::folder_for_test(account.id, "Deleted", SpecialUse::Trash);
    folder.path = "trash:server-mailbox".to_owned();
    store.insert_folder(&folder).unwrap();
    let config = AppConfig::default();
    assert!(prepare(&store, &config, folder.id).is_err());
    crate::folder::set_empty_role(
        &store,
        &config,
        account.id,
        folder.id,
        Some(SpecialUse::Trash),
    )
    .unwrap();
    assert_eq!(
        prepare(&store, &config, folder.id).unwrap().local_count(),
        Some(0)
    );
}

#[test]
fn empty_folder_uses_confirmed_roles_and_rejects_legacy_nested_names() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = crate::tests::account_for_test("roles@example.invalid");
    store.insert_account(&account).unwrap();
    let config = AppConfig::default();
    for (path, role, allowed) in [
        ("Projects/Trash", None, false),
        ("Reports/Junk", None, false),
        ("Trash", None, false),
        ("Projects/Discarded", Some(SpecialUse::Trash), true),
        ("Everything", Some(SpecialUse::All), false),
    ] {
        let mut folder = crate::tests::folder_for_test(account.id, path, SpecialUse::Trash);
        store.insert_folder(&folder).unwrap();
        // 上一版本曾把同名推断落为旧证据，不能授权。
        store
            .set_protocol_folder_sync_state(
                account.id,
                folder.id,
                "imap_folder_role",
                &format!("trash:{path}"),
            )
            .unwrap();
        assert!(prepare(&store, &config, folder.id).is_err());
        folder.special_use = role;
        store
            .persist_imap_folder_roles(account.id, &[folder.clone()])
            .unwrap();
        assert_eq!(
            prepare(&store, &config, folder.id).is_ok(),
            allowed,
            "{path}"
        );
        assert!(
            crate::folder::is_system_folder(&store, &folder).unwrap(),
            "{path}"
        );
        if path == "Trash" {
            store
                .upsert_imap_folder_state(
                    account.id,
                    &mailbox_core::ImapFolderState {
                        folder_id: folder.id,
                        uid_validity: Some(41),
                        uid_next: None,
                        highest_modseq: None,
                        cursor_json: "{}".to_owned(),
                        error_json: None,
                    },
                )
                .unwrap();
            let state =
                || crate::folder::folder_role(&store, &folder, account.protocol, false).unwrap();
            assert!(state().can_assign_empty);
            crate::folder::set_empty_role(
                &store,
                &config,
                account.id,
                folder.id,
                Some(SpecialUse::Trash),
            )
            .unwrap();
            assert!(state().can_empty);
            assert_eq!(
                prepare(&store, &config, folder.id).unwrap().uid_validity,
                Some(41)
            );
            crate::folder::set_empty_role(&store, &config, account.id, folder.id, None).unwrap();
            assert!(!state().can_empty);
            assert!(prepare(&store, &config, folder.id).is_err());
        }
    }
}

#[test]
fn empty_junk_removes_its_messages_without_moving_them_to_trash() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = Account {
        id: Uuid::new_v4(),
        email: "fixture@example.invalid".into(),
        display_name: "Fixture".into(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).unwrap();
    let [junk, trash, inbox] =
        [SpecialUse::Junk, SpecialUse::Trash, SpecialUse::Inbox].map(|kind| {
            let folder = Folder {
                id: Uuid::new_v4(),
                account_id: account.id,
                name: kind.as_str().into(),
                path: kind.as_str().into(),
                special_use: Some(kind),
                subscribed: true,
                parent_id: None,
            };
            store.insert_folder(&folder).unwrap();
            let id = Uuid::new_v4();
            store
                .insert_message_envelope(&MessageEnvelope {
                    id,
                    account_id: account.id,
                    folder_id: folder.id,
                    from: EmailAddress {
                        display_name: None,
                        address: "sender@example.invalid".into(),
                    },
                    subject: "Fixture".into(),
                    snippet: String::new(),
                    seen: false,
                    flagged: false,
                    pinned: false,
                    has_attachment: false,
                    date_epoch: None,
                    thread_id: None,
                    rfc_message_id: None,
                    in_reply_to: None,
                    category_bucket: None,
                    sub_kind: None,
                    extracted_code: None,
                    snoozed_until_epoch: None,
                    is_vip: false,
                })
                .unwrap();
            (folder.id, id)
        });
    assert!(validated_folder(&store, &AppConfig::default(), inbox.0).is_err());
    assert_eq!(
        remove_cached(&store, junk.0, vec![junk.1], None, false).unwrap(),
        1
    );
    assert!(store.message_envelope(junk.1).is_err());
    assert_eq!(
        store.list_message_ids_by_folder(trash.0, 10, 0).unwrap(),
        [trash.1]
    );
    assert!(store.message_envelope(inbox.1).is_ok());
    assert_eq!(
        remove_cached(&store, trash.0, vec![trash.1], None, false).unwrap(),
        1
    );
    assert!(store.message_envelope(trash.1).is_err());
}
