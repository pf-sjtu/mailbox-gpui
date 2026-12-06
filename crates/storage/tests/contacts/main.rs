#![allow(clippy::wildcard_imports)]
//! 联系人 CRUD 与从邮件添加联系人测试。

#[path = "../support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountStatus, AuthType, Contact, ContactEmail, ContactEmailKind, ContactGroup,
    ContactGroupMember, ContactPhone, ContactPhoneKind, ContactRecord, ContactSource, EmailAddress,
    Folder, MessageEnvelope, ProtocolKind, SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

fn contact_record(account_id: Uuid, display_name: &str, email: &str) -> ContactRecord {
    let contact_id = Uuid::new_v4();
    ContactRecord {
        contact: Contact {
            id: contact_id,
            account_id,
            display_name: display_name.to_owned(),
            family_name: None,
            given_name: None,
            sort_key: display_name.to_ascii_lowercase(),
            source: ContactSource::Manual,
            organization: None,
            title: None,
            notes: None,
            vip: false,
            is_deleted: false,
            rev: 1,
        },
        emails: vec![ContactEmail {
            id: Uuid::new_v4(),
            contact_id,
            address: email.to_owned(),
            kind: ContactEmailKind::Other,
            is_primary: true,
        }],
        phones: Vec::new(),
    }
}

fn enterprise_contact_record(account_id: Uuid, display_name: &str, email: &str) -> ContactRecord {
    let mut record = contact_record(account_id, display_name, email);
    record.contact.source = ContactSource::Enterprise;
    record
}

fn contact_group(account_id: Uuid, name: &str) -> ContactGroup {
    ContactGroup {
        id: Uuid::new_v4(),
        account_id,
        name: name.to_owned(),
        color: Some("#4b7bec".to_owned()),
        sort_order: 0,
        rev: 1,
    }
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

fn seed_folder(store: &MailboxStore, account_id: Uuid) -> Folder {
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("folder inserts");
    folder
}

fn seed_message(
    store: &MailboxStore,
    account_id: Uuid,
    folder_id: Uuid,
    display_name: Option<&str>,
    address: &str,
    subject: &str,
) -> MessageEnvelope {
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: display_name.map(str::to_owned),
            address: address.to_owned(),
        },
        subject: subject.to_owned(),
        snippet: subject.to_owned(),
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
    message
}

mod part1;
mod part2;
