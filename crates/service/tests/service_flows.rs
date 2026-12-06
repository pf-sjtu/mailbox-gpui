//! 通过公开命令验证独立 Mailbox 资料目录中的持久化行为。

#[path = "service_flows/accounts.rs"]
mod accounts;
#[path = "service_flows/b5b_jmap.rs"]
mod b5b_jmap;
#[path = "service_flows/b5b_outbox.rs"]
mod b5b_outbox;
#[path = "service_flows/b5b_revalidate.rs"]
mod b5b_revalidate;
#[path = "service_flows/b5b_rules.rs"]
mod b5b_rules;
#[cfg(feature = "sqlcipher")]
#[path = "service_flows/b5b_storage.rs"]
mod b5b_storage;
#[path = "service_flows/b5c_graph.rs"]
mod b5c_graph;
#[cfg(feature = "pop3-loopback-fixture")]
#[path = "service_flows/b5c_imap.rs"]
mod b5c_imap;
#[path = "service_flows/b5c_rules.rs"]
mod b5c_rules;
#[path = "service_flows/b5c_temp_send.rs"]
mod b5c_temp_send;
#[path = "service_flows/calendar.rs"]
mod calendar;
#[path = "service_flows/compose.rs"]
mod compose;
#[path = "service_flows/config.rs"]
mod config;
#[path = "service_flows/contacts.rs"]
mod contacts;
#[path = "service_flows/crypto.rs"]
mod crypto;
#[path = "service_flows/exchange.rs"]
mod exchange;
#[path = "service_flows/folders.rs"]
mod folders;
#[cfg(feature = "pop3-loopback-fixture")]
#[path = "service_flows/greenmail.rs"]
mod greenmail;
#[path = "service_flows/jev.rs"]
mod jev;
#[path = "service_flows/maintenance.rs"]
mod maintenance;
#[path = "service_flows/messages.rs"]
mod messages;
#[path = "service_flows/model.rs"]
mod model;
#[path = "service_flows/notifications.rs"]
mod notifications;
#[path = "service_flows/outbox.rs"]
mod outbox;
#[path = "service_flows/reader.rs"]
mod reader;
#[path = "service_flows/rules.rs"]
mod rules;
#[path = "service_flows/scheduler.rs"]
mod scheduler;
#[path = "service_flows/search_ast.rs"]
mod search_ast;
#[path = "service_flows/sieve.rs"]
mod sieve;
#[path = "service_flows/statistics.rs"]
mod statistics;
#[path = "service_flows/tempmail.rs"]
mod tempmail;
#[path = "service_flows/triage.rs"]
mod triage;
#[path = "service_flows/unsubscribe.rs"]
mod unsubscribe;

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse,
};
use mailbox_storage::MailboxStore;
use serde::de::DeserializeOwned;
use serde_json::Value;
#[path = "service_flows/profile.rs"]
mod profile;
use profile::isolated_profile;
use uuid::Uuid;

fn request<T: DeserializeOwned>(fields: Value) -> T {
    serde_json::from_value(fields).unwrap()
}

fn account(store: &MailboxStore, email: &str, protocol: ProtocolKind) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: email.to_owned(),
        display_name: email.to_owned(),
        protocol,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).unwrap();
    account
}

fn folder(
    store: &MailboxStore,
    account: &Account,
    name: &str,
    special_use: Option<SpecialUse>,
    parent: Option<&Folder>,
) -> Folder {
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: name.to_owned(),
        path: parent.map_or_else(
            || name.to_owned(),
            |parent| format!("{}/{name}", parent.path),
        ),
        special_use,
        subscribed: true,
        parent_id: parent.map(|parent| parent.id),
    };
    store.insert_folder(&folder).unwrap();
    folder
}

fn message(store: &MailboxStore, folder: &Folder, subject: &str, date: i64) -> Uuid {
    let id = Uuid::new_v4();
    store
        .insert_message_envelope(&MessageEnvelope {
            id,
            account_id: folder.account_id,
            folder_id: folder.id,
            from: EmailAddress {
                display_name: Some("Fixture Sender".to_owned()),
                address: "sender@example.test".to_owned(),
            },
            subject: subject.to_owned(),
            snippet: String::new(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: Some(date),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        })
        .unwrap();
    id
}
