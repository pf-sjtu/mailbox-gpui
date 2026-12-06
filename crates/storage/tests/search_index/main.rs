#![allow(clippy::wildcard_imports)]
//! FTS5 全文索引测试。

use mailbox_core::{Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_storage::{
    AdvancedSearchQuery, MailboxStore, SearchHitField, SearchSort, parse_advanced_search_syntax,
};
use uuid::Uuid;

fn assert_search_ids(store: &MailboxStore, query: &str, expected: &[Uuid]) {
    let hits = store.search_messages(query).expect("search succeeds");
    assert_eq!(hits, expected, "query={query}");
}

fn seed_message(
    store: &MailboxStore,
    subject: &str,
    snippet: &str,
) -> (Account, Folder, MessageEnvelope) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: subject.to_owned(),
        snippet: snippet.to_owned(),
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

    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    (account, folder, message)
}

#[path = "../support/legacy_search.rs"]
mod legacy_search;
mod part1;
mod part2;
mod phrase_repair;
mod phrases;
mod round11;
mod round11_corpus;
mod round12;
mod round12_corpus;
mod round13;
