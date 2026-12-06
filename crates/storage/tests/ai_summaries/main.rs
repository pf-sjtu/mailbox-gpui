#![allow(clippy::wildcard_imports)]
//! AI 分级（`message_ai_summaries` + `body_partial`）存储测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

mod part1;
mod part2;

pub(crate) fn seed(store: &MailboxStore) -> (Account, Folder) {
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
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    (account, folder)
}

pub(crate) fn message(
    account_id: Uuid,
    folder_id: Uuid,
    subject: &str,
    date_epoch: i64,
) -> MessageEnvelope {
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: subject.to_owned(),
        snippet: "snippet".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(date_epoch),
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
