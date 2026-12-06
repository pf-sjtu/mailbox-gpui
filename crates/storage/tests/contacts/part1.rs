use super::*;

#[test]
fn upserts_lists_soft_deletes_and_restores_contacts() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let contact_id = Uuid::new_v4();
    let record = ContactRecord {
        contact: Contact {
            id: contact_id,
            account_id: account.id,
            display_name: "Alice".to_owned(),
            family_name: Some("Liddell".to_owned()),
            given_name: Some("Alice".to_owned()),
            sort_key: "alice".to_owned(),
            source: ContactSource::Manual,
            organization: Some("Wonderland".to_owned()),
            title: Some("PM".to_owned()),
            notes: Some("VIP customer".to_owned()),
            vip: true,
            is_deleted: false,
            rev: 1,
        },
        emails: vec![
            ContactEmail {
                id: Uuid::new_v4(),
                contact_id,
                address: "alice@example.com".to_owned(),
                kind: ContactEmailKind::Work,
                is_primary: true,
            },
            ContactEmail {
                id: Uuid::new_v4(),
                contact_id,
                address: "alice.home@example.com".to_owned(),
                kind: ContactEmailKind::Home,
                is_primary: false,
            },
        ],
        phones: vec![ContactPhone {
            id: Uuid::new_v4(),
            contact_id,
            number: "+1-555-0100".to_owned(),
            kind: ContactPhoneKind::Mobile,
        }],
    };

    store.upsert_contact(&record).expect("contact upserts");

    let contacts = store
        .list_contacts(account.id, false)
        .expect("contacts list");
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].emails.len(), 2);
    assert_eq!(contacts[0].phones.len(), 1);
    assert_eq!(
        store
            .contact_id_by_email("ALICE+tag@example.com")
            .expect("email lookup"),
        Some(contact_id)
    );

    store
        .soft_delete_contact(contact_id)
        .expect("contact soft deletes");
    assert!(
        store
            .list_contacts(account.id, false)
            .expect("contacts list")
            .is_empty()
    );
    assert!(
        store
            .contact_by_id(contact_id)
            .expect("contact reads")
            .contact
            .is_deleted
    );

    store.restore_contact(contact_id).expect("contact restores");
    assert!(
        !store
            .contact_by_id(contact_id)
            .expect("contact reads")
            .contact
            .is_deleted
    );
}

#[test]
fn rejects_invalid_and_duplicate_contact_emails() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let first = contact_record(account.id, "Alice", "alice@example.com");
    store.upsert_contact(&first).expect("first contact upserts");

    let duplicate = contact_record(account.id, "Alice 2", "alice+tag@example.com");
    assert!(store.upsert_contact(&duplicate).is_err());

    let invalid = contact_record(account.id, "Broken", "not-an-email");
    assert!(store.upsert_contact(&invalid).is_err());
}

#[test]
fn adds_sender_as_contact_without_duplicate() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let folder = seed_folder(&store, account.id);
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Sender".to_owned()),
            address: "sender@example.com".to_owned(),
        },
        subject: "Hello".to_owned(),
        snippet: "Hello".to_owned(),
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
    };
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let first = store
        .add_sender_as_contact(message.id)
        .expect("sender contact adds");
    let second = store
        .add_sender_as_contact(message.id)
        .expect("sender contact reuses");

    assert_eq!(first.contact.id, second.contact.id);
    assert_eq!(first.contact.display_name, "Sender");
    assert_eq!(first.emails[0].address, "sender@example.com");
    assert_eq!(
        store
            .list_contacts(account.id, false)
            .expect("contacts list")
            .len(),
        1
    );
}

#[test]
fn autocomplete_prefers_matching_contacts_and_dedupes_history() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let folder = seed_folder(&store, account.id);
    let vip = contact_record(account.id, "Alice VIP", "alice@example.com");
    store.upsert_contact(&vip).expect("vip contact upserts");
    for index in 0..3 {
        seed_message(
            &store,
            account.id,
            folder.id,
            Some("Alice Old"),
            "alice+old@example.com",
            &format!("Alice history {index}"),
        );
    }
    for index in 0..5 {
        seed_message(
            &store,
            account.id,
            folder.id,
            Some("Alfred Frequent"),
            "alfred@example.com",
            &format!("Alfred history {index}"),
        );
    }

    let suggestions = store
        .autocomplete_recipients(account.id, "al", 8)
        .expect("recipient suggestions");

    assert_eq!(suggestions.len(), 2);
    assert_eq!(suggestions[0].address, "alice@example.com");
    assert_eq!(suggestions[0].display_name.as_deref(), Some("Alice VIP"));
    assert!(suggestions[0].contact_id.is_some());
    assert!(!suggestions[0].unsaved);
    assert_eq!(suggestions[0].history_count, 3);
    assert_eq!(suggestions[1].address, "alfred@example.com");
    assert!(suggestions[1].contact_id.is_none());
    assert!(suggestions[1].unsaved);
    assert_eq!(suggestions[1].history_count, 5);
}

#[test]
fn autocomplete_limits_results_and_requires_query_text() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let folder = seed_folder(&store, account.id);
    for index in 0..10 {
        seed_message(
            &store,
            account.id,
            folder.id,
            Some(&format!("Person {index}")),
            &format!("person{index}@example.com"),
            &format!("Person history {index}"),
        );
    }

    assert!(
        store
            .autocomplete_recipients(account.id, "", 8)
            .expect("empty suggestions")
            .is_empty()
    );
    assert_eq!(
        store
            .autocomplete_recipients(account.id, "person", 20)
            .expect("limited suggestions")
            .len(),
        8
    );
}

#[test]
fn contact_groups_expand_active_member_primary_emails() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let group = contact_group(account.id, "Investors");
    store.upsert_contact_group(&group).expect("group upserts");
    let alice = contact_record(account.id, "Alice", "alice@example.com");
    let bob = contact_record(account.id, "Bob", "bob@example.com");
    store.upsert_contact(&alice).expect("alice upserts");
    store.upsert_contact(&bob).expect("bob upserts");
    store
        .soft_delete_contact(bob.contact.id)
        .expect("bob deletes");
    store
        .set_contact_group_members(
            group.id,
            &[
                ContactGroupMember {
                    group_id: group.id,
                    contact_id: alice.contact.id,
                },
                ContactGroupMember {
                    group_id: group.id,
                    contact_id: bob.contact.id,
                },
            ],
        )
        .expect("members set");

    let expansion = store
        .expand_contact_group_recipients(group.id, 50)
        .expect("group expands");

    assert_eq!(expansion.group_id, group.id);
    assert_eq!(expansion.recipients.len(), 1);
    assert_eq!(expansion.recipients[0].address, "alice@example.com");
    assert_eq!(expansion.skipped_deleted_count, 1);
    assert_eq!(expansion.deduplicated_count, 0);
    assert!(!expansion.requires_confirmation);
}

#[test]
fn large_contact_group_expansion_requires_confirmation() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let group = contact_group(account.id, "Large");
    store.upsert_contact_group(&group).expect("group upserts");
    let mut members = Vec::new();
    for index in 0..51 {
        let contact = contact_record(
            account.id,
            &format!("Person {index}"),
            &format!("person{index}@example.com"),
        );
        store.upsert_contact(&contact).expect("contact upserts");
        members.push(ContactGroupMember {
            group_id: group.id,
            contact_id: contact.contact.id,
        });
    }
    store
        .set_contact_group_members(group.id, &members)
        .expect("members set");

    let expansion = store
        .expand_contact_group_recipients(group.id, 50)
        .expect("group expands");

    assert_eq!(expansion.recipients.len(), 51);
    assert!(expansion.requires_confirmation);
}

#[test]
fn enterprise_directory_import_adds_enterprise_contacts_and_skips_local_conflicts() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let local = contact_record(account.id, "Local Alice", "alice@example.com");
    store.upsert_contact(&local).expect("local upserts");
    let enterprise_alice =
        enterprise_contact_record(account.id, "Enterprise Alice", "alice@example.com");
    let enterprise_bob = enterprise_contact_record(account.id, "Enterprise Bob", "bob@example.com");

    let result = store
        .import_enterprise_contacts(account.id, &[enterprise_alice, enterprise_bob])
        .expect("enterprise imports");

    assert_eq!(result.imported_count, 1);
    assert_eq!(result.skipped_conflict_count, 1);
    assert_eq!(result.failed_count, 0);
    let contacts = store
        .list_contacts(account.id, false)
        .expect("contacts list");
    assert_eq!(contacts.len(), 2);
    assert!(
        contacts
            .iter()
            .any(|record| record.contact.display_name == "Local Alice")
    );
    assert!(contacts.iter().any(|record| {
        record.contact.display_name == "Enterprise Bob"
            && record.contact.source == ContactSource::Enterprise
    }));
}
