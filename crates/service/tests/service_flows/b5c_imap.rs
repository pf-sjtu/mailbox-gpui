//! 通过真实 IMAPS 会话、SQLite 和公开服务入口验证远端操作。
use super::{account, folder, message};
use mailbox_core::{
    Account, AccountServerConfig, AppConfig, AppPaths, CredentialKind, CredentialTarget, Folder,
    ImapFolderState, ImapMessageUid, MailServerPreset, ProtocolKind, SecretStore, SocketSecurity,
    SpecialUse, SyncPreferences,
};
use mailbox_storage::{AppSecretStore, MailboxStore};
use uuid::Uuid;

#[path = "b5c_imap/archive.rs"]
mod archive;
#[path = "b5c_imap/draft.rs"]
mod draft;
#[path = "b5c_imap/onboard.rs"]
mod onboard;
#[path = "b5c_imap/outbox.rs"]
mod outbox;
#[path = "b5c_imap/reader.rs"]
mod reader;
#[path = "b5c_imap/revalidate.rs"]
mod revalidate;
#[path = "b5c_imap/smtp.rs"]
mod smtp;
#[path = "b5c_imap/sync.rs"]
mod sync;

#[path = "b5c_imap/fixture.rs"]
mod fixture;
use fixture::{Imaps, OPEN_INBOX, PASSWORD, Step, USER};

const VALIDITY: u64 = 7;

fn configure(paths: &AppPaths, port: u16) -> (MailboxStore, Account, Folder) {
    AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        notifications: Some(mailbox_core::NotificationSettings {
            system_enabled: false,
            sound_enabled: false,
        }),
        ..AppConfig::default()
    }
    .save_to_paths(paths)
    .unwrap();
    let store = MailboxStore::open_app_database(paths).unwrap();
    let owner = account(&store, USER, ProtocolKind::ImapSmtp);
    let endpoint = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port,
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: endpoint.clone(),
            outgoing: endpoint,
            auth_hint: "fixture".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            PASSWORD,
        )
        .unwrap();
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    (store, owner, inbox)
}

fn mapped_message(store: &MailboxStore, inbox: &Folder, uid: u32) -> ImapMessageUid {
    seed_mailbox_state(store, inbox, VALIDITY, 43);
    let message_id = message(
        store,
        inbox,
        "IMAPS fixture",
        chrono::Utc::now().timestamp(),
    );
    let mapping = ImapMessageUid {
        account_id: inbox.account_id,
        folder_id: inbox.id,
        message_id,
        uid_validity: VALIDITY,
        uid,
    };
    store.upsert_imap_message_uid(&mapping).unwrap();
    mapping
}

fn assert_unread(store: &MailboxStore, id: Uuid) {
    assert!(!store.message_envelope(id).unwrap().seen);
}

fn seed_mailbox_state(store: &MailboxStore, folder: &Folder, validity: u64, next: u64) {
    store
        .upsert_imap_folder_state(
            folder.account_id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(validity),
                uid_next: Some(next),
                highest_modseq: None,
                cursor_json: "{}".to_owned(),
                error_json: None,
            },
        )
        .unwrap();
}
