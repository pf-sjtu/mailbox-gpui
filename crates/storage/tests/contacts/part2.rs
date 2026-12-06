use super::*;

#[test]
fn v51_read_only_completion_and_v52_migration_handle_both_history_layouts() {
    for has_history in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        let store = MailboxStore::open(&path).unwrap();
        let account = seed_account(&store);
        let inbox = seed_folder(&store, account.id);
        seed_message(
            &store,
            account.id,
            inbox.id,
            Some("Alice"),
            "alice@example.test",
            "Hello",
        );
        let recipient = EmailAddress {
            display_name: Some("Bob".to_owned()),
            address: "bob@example.test".to_owned(),
        };
        if has_history {
            store
                .record_recipient_history(account.id, std::slice::from_ref(&recipient))
                .unwrap();
        }
        drop(store);
        super::legacy_search::rewrite(&path, 51);
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute("DELETE FROM schema_migrations WHERE version > 51", [])
            .unwrap();
        if !has_history {
            raw.execute("DROP TABLE recipient_history", []).unwrap();
        }

        let reader = MailboxStore::open_read_only(&path).unwrap();
        assert_eq!(reader.schema_version().unwrap(), 51);
        let incoming = reader
            .autocomplete_recipients(account.id, "ali", 8)
            .unwrap();
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].address, "alice@example.test");
        assert_eq!(
            reader
                .autocomplete_recipients(account.id, "bob", 8)
                .unwrap()
                .len(),
            usize::from(has_history)
        );
        assert_eq!(
            reader.table_exists("recipient_history").unwrap(),
            has_history
        );

        let writer = MailboxStore::open(&path).unwrap();
        assert_eq!(
            writer.schema_version().unwrap(),
            mailbox_storage::SCHEMA_VERSION
        );
        assert!(reader.table_exists("recipient_history").unwrap());
        writer
            .record_recipient_history(account.id, &[recipient])
            .unwrap();
        let outgoing = reader
            .autocomplete_recipients(account.id, "bob", 8)
            .unwrap();
        assert_eq!(outgoing.len(), 1);
        assert_eq!(outgoing[0].display_name.as_deref(), Some("Bob"));
        assert_eq!(outgoing[0].history_count, 1 + u32::from(has_history));
    }
}

#[test]
fn imports_and_exports_vcard_core_fields() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let input = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Alice Liddell\r\nN:Liddell;Alice;;;\r\nEMAIL;TYPE=WORK:alice@example.com\r\nTEL;TYPE=CELL:+1-555-0100\r\nORG:Wonderland\r\nTITLE:PM\r\nNOTE:VIP customer\r\nEND:VCARD\r\n";

    let result = store
        .import_vcard_contacts(account.id, input)
        .expect("vcard imports");

    assert_eq!(result.imported_count, 1);
    assert_eq!(result.failed_count, 0);
    let contact = store
        .list_contacts(account.id, false)
        .expect("contacts list")
        .into_iter()
        .next()
        .expect("contact imported");
    assert_eq!(contact.contact.display_name, "Alice Liddell");
    assert_eq!(contact.contact.family_name.as_deref(), Some("Liddell"));
    assert_eq!(contact.contact.given_name.as_deref(), Some("Alice"));
    assert_eq!(contact.contact.organization.as_deref(), Some("Wonderland"));
    assert_eq!(contact.contact.title.as_deref(), Some("PM"));
    assert_eq!(contact.emails[0].kind, ContactEmailKind::Work);
    assert_eq!(contact.phones[0].kind, ContactPhoneKind::Mobile);

    let exported = store
        .export_vcard_contacts(&[contact.contact.id])
        .expect("vcard exports");
    assert!(exported.contains("VERSION:3.0"));
    assert!(exported.contains("FN:Alice Liddell"));
    assert!(exported.contains("EMAIL;TYPE=WORK:alice@example.com"));
    assert!(exported.contains("TEL;TYPE=CELL:+1-555-0100"));
}
