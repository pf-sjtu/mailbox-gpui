#![allow(clippy::wildcard_imports)]
//! 离线待发/待操作队列测试。

#[path = "../support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountStatus, AuthType, MessageEnvelope, OutboxOperation, OutboxOperationKind,
    OutboxOperationStatus, ProtocolKind, ScheduledSend, ScheduledSendStatus, SpecialUse,
};
use mailbox_storage::{MailboxStore, OutboxReconciliationResult};
use uuid::Uuid;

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

fn seed_draft(store: &MailboxStore, account: &Account) -> Uuid {
    let folder = mailbox_core::Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Drafts".to_owned(),
        path: "Drafts".to_owned(),
        special_use: Some(SpecialUse::Drafts),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: mailbox_core::EmailAddress {
            display_name: None,
            address: account.email.clone(),
        },
        subject: "Draft".to_owned(),
        snippet: "Draft".to_owned(),
        seen: true,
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
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    message.id
}

fn scheduled_send(
    account_id: Uuid,
    draft_message_id: Uuid,
    scheduled_at_epoch_secs: i64,
) -> ScheduledSend {
    ScheduledSend {
        id: Uuid::new_v4(),
        account_id,
        draft_message_id,
        scheduled_at_epoch_secs,
        status: ScheduledSendStatus::Pending,
        remote_message_id: None,
        last_error: None,
    }
}

fn outbox_operation(
    account_id: Uuid,
    kind: OutboxOperationKind,
    payload_json: &str,
) -> OutboxOperation {
    OutboxOperation {
        id: Uuid::new_v4(),
        account_id,
        kind,
        payload_json: payload_json.to_owned(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    }
}

mod part1;
mod part2;
mod scheduled_claim;
mod view_controls;
