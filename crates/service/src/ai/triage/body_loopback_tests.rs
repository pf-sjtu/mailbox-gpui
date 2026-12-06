use super::run_body_stage;
use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{
    Account, AccountServerConfig, AccountStatus, AiTriageConfig, AppConfig, AuthType,
    CredentialKind, CredentialTarget, EmailAddress, Folder, ImapAuthKind, ImapFolderState,
    ImapMessageUid, MailServerPreset, MessageEnvelope, ProtocolKind, SecretStore, SocketSecurity,
    SpecialUse,
};
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use std::time::Duration;
use uuid::Uuid;

#[path = "../../../tests/service_flows/greenmail_fixture.rs"]
mod greenmail;

use crate::tests::b5c_imaps as imaps;

fn seed_folder(store: &MailboxStore, account_id: Uuid, name: &str) -> Folder {
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id,
        name: name.to_owned(),
        path: name.to_owned(),
        special_use: (name == "INBOX").then_some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).unwrap();
    folder
}

fn seed_message(store: &MailboxStore, folder: &Folder, subject: &str, date: Option<i64>) -> Uuid {
    let id = Uuid::new_v4();
    store
        .insert_message_envelope(&MessageEnvelope {
            id,
            account_id: folder.account_id,
            folder_id: folder.id,
            from: EmailAddress {
                display_name: None,
                address: "sender@example.test".to_owned(),
            },
            subject: subject.to_owned(),
            snippet: String::new(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: date,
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

async fn append(
    remote: &AsyncImapClient,
    store: &MailboxStore,
    folder: &Folder,
    subject: &str,
) -> (u32, u64) {
    let raw = format!(
        "From: Fixture <sender@example.test>\r\nTo: {}\r\nSubject: {subject}\r\nDate: Tue, 01 Apr 2025 10:00:00 +0000\r\nMessage-ID: <{}@example.test>\r\nContent-Type: text/plain\r\n\r\nBody for {subject}\r\n",
        greenmail::EMAIL,
        Uuid::new_v4()
    );
    let result = remote
        .append_rfc822_message(
            greenmail::EMAIL,
            greenmail::PASSWORD,
            &folder.path,
            raw.as_bytes(),
            None,
            ImapAuthKind::Password,
        )
        .await
        .unwrap();
    let validity = result.uid_validity.unwrap();
    store
        .upsert_imap_folder_state(
            folder.account_id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(validity),
                uid_next: None,
                highest_modseq: None,
                cursor_json: "{}".to_owned(),
                error_json: None,
            },
        )
        .unwrap();
    (result.new_uid.unwrap(), validity)
}

#[tokio::test]
#[ignore = "需本机 Java 和 GreenMail，供专项回环验证"]
#[allow(
    clippy::too_many_lines,
    reason = "同一回环场景核对邮件移动、日期修复及分诊不外发"
)]
async fn prefetch_heals_missing_dates_and_moved_messages_without_ai_dispatch() {
    let Some(paths) = crate::tests::profile::isolated_profile(
        "ai::triage::body_stage::body_loopback_tests::prefetch_heals_missing_dates_and_moved_messages_without_ai_dispatch",
    ) else {
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let (_server, imap, _) = greenmail::greenmail(temp.path()).await;
    let config = AppConfig {
        ai_triage: AiTriageConfig {
            auto_summary_enabled: false,
            ..AiTriageConfig::default()
        },
        ..AppConfig::default()
    };
    config.save_to_paths(&paths).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = Account {
        id: Uuid::new_v4(),
        email: greenmail::EMAIL.to_owned(),
        display_name: "Fixture".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).unwrap();
    let preset = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: imap,
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: account.id,
            source: "manual_override".to_owned(),
            domain: "example.test".to_owned(),
            incoming: preset.clone(),
            outgoing: preset,
            auth_hint: "app_password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(account.id, CredentialKind::ImapPassword),
            greenmail::PASSWORD,
        )
        .unwrap();
    let remote = AsyncImapClient::new(ImapConnectionConfig {
        account_id: account.id,
        host: "127.0.0.1".to_owned(),
        port: imap,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(5),
    });
    let inbox = seed_folder(&store, account.id, "INBOX");
    let archive = seed_folder(&store, account.id, "Archive");
    remote
        .create_folder(
            greenmail::EMAIL,
            greenmail::PASSWORD,
            &archive.path,
            ImapAuthKind::Password,
        )
        .await
        .unwrap();
    let (current_uid, validity) = append(&remote, &store, &inbox, "Regular candidate").await;
    let current = seed_message(
        &store,
        &inbox,
        "Regular candidate",
        Some(super::now_epoch_secs()),
    );
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: account.id,
            folder_id: inbox.id,
            message_id: current,
            uid_validity: validity,
            uid: current_uid,
        })
        .unwrap();
    let (here_uid, _) = append(&remote, &store, &inbox, "Missing date here").await;
    let here = seed_message(&store, &inbox, "Missing date here", None);
    let (moved_uid, _) = append(&remote, &store, &archive, "Missing date moved").await;
    let moved = seed_message(&store, &inbox, "Missing date moved", None);
    let missing = seed_message(&store, &inbox, "Missing on the server", None);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let legacy = blobs
        .put_message_body(moved, b"<html>Legacy cached fragment</html>")
        .unwrap();
    store
        .set_message_body_ref_partial(moved, &legacy, true)
        .unwrap();

    assert_eq!(run_body_stage(&config.ai_triage, &paths).await, (3, 1));
    for (id, folder, uid, subject) in [
        (current, &inbox, current_uid, "Regular candidate"),
        (here, &inbox, here_uid, "Missing date here"),
        (moved, &archive, moved_uid, "Missing date moved"),
    ] {
        let envelope = store.message_envelope(id).unwrap();
        assert!(envelope.date_epoch.is_some());
        assert_eq!(envelope.folder_id, folder.id);
        assert!(!envelope.seen);
        let mapping = store.imap_uid_by_message_id(id).unwrap().unwrap();
        assert_eq!((mapping.folder_id, mapping.uid), (folder.id, uid));
        assert!(
            store
                .message_body_ref_state(id)
                .unwrap()
                .is_some_and(|(reference, _)| reference != legacy)
        );
        assert_eq!(
            crate::sync_commands::message_get_body(crate::sync_commands::MessageBodyRequestDto {
                message_id: id.to_string(),
                request_id: None
            })
            .await
            .unwrap()
            .text
            .trim(),
            format!("Body for {subject}")
        );
    }
    assert!(store.message_body_ref_state(missing).unwrap().is_none());
    let failure = store.message_ai_summary(missing).unwrap().unwrap();
    assert!(failure.last_error.unwrap().starts_with("BODY:"));
    assert_eq!(run_body_stage(&config.ai_triage, &paths).await, (0, 0));
}

#[tokio::test]
async fn b5c_body_stage_recovers_a_moved_message_and_backs_off_an_unmatched_message() {
    use imaps::{PASSWORD, USER};

    let Some(paths) = crate::tests::profile::isolated_profile(concat!(
        "ai::triage::body_stage::body_loopback_tests::",
        "b5c_body_stage_recovers_a_moved_message_and_backs_off_an_unmatched_message"
    )) else {
        return;
    };
    let fixture = start_moved_fixture();
    let config = AppConfig {
        ai_triage: AiTriageConfig {
            auto_download_enabled: true,
            auto_summary_enabled: false,
            ..AiTriageConfig::default()
        },
        ..AppConfig::default()
    };
    config.save_to_paths(&paths).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = crate::tests::account_for_test(USER);
    store.insert_account(&account).unwrap();
    let incoming = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: fixture.port,
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: account.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: incoming.clone(),
            outgoing: incoming,
            auth_hint: "app_password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(account.id, CredentialKind::ImapPassword),
            PASSWORD,
        )
        .unwrap();
    let inbox = seed_folder(&store, account.id, "INBOX");
    let projects = seed_folder(&store, account.id, "Projects");
    for (folder, uid_validity, uid_next) in [(&inbox, 7, 43), (&projects, 8, 31)] {
        store
            .upsert_imap_folder_state(
                account.id,
                &ImapFolderState {
                    folder_id: folder.id,
                    uid_validity: Some(uid_validity),
                    uid_next: Some(uid_next),
                    highest_modseq: None,
                    cursor_json: "{}".to_owned(),
                    error_json: None,
                },
            )
            .unwrap();
    }
    let moved = seed_message(&store, &inbox, "Moved   fixture", None);
    let missing = seed_message(&store, &inbox, "Absent fixture", None);

    assert_eq!(run_body_stage(&config.ai_triage, &paths).await, (1, 1));
    let healed = store.message_envelope(moved).unwrap();
    assert_eq!(healed.folder_id, projects.id);
    assert!(healed.date_epoch.is_some());
    assert!(!healed.seen);
    let mapping = store.imap_uid_by_message_id(moved).unwrap().unwrap();
    assert_eq!(
        (mapping.folder_id, mapping.uid, mapping.uid_validity),
        (projects.id, 30, 8)
    );
    let (reference, partial) = store.message_body_ref_state(moved).unwrap().unwrap();
    assert!(!partial);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    assert_eq!(blobs.read(&reference).unwrap(), MOVED_MIME.as_bytes());
    assert!(store.message_body_ref_state(missing).unwrap().is_none());
    let failed = store.message_ai_summary(missing).unwrap().unwrap();
    assert!(failed.last_error.unwrap().starts_with("BODY:"));
    assert_eq!(run_body_stage(&config.ai_triage, &paths).await, (0, 0));
    fixture.finish();
}

const MOVED_MIME: &str = concat!(
    "From: sender@example.test\r\nTo: loopback@example.test\r\n",
    "Date: Sat, 05 Dec 2026 10:00:00 +0000\r\nSubject: Moved fixture\r\n",
    "Message-ID: <moved-triage@example.test>\r\nContent-Type: text/plain\r\n\r\n",
    "Moved fixture body\r\n"
);

fn start_moved_fixture() -> imaps::Imaps {
    const PROJECTS: imaps::Step<'static> = (
        "EXAMINE \"Projects\"",
        "* 1 EXISTS\r\n* OK [UIDVALIDITY 8] stable\r\n* OK [UIDNEXT 31] next\r\n",
        "OK [READ-ONLY] examined",
    );
    let body_response = format!(
        "* 1 FETCH (UID 30 BODY[] {{{}}}\r\n{MOVED_MIME})\r\n",
        MOVED_MIME.len()
    );
    imaps::Imaps::start(&[
        &[
            imaps::OPEN_INBOX,
            (
                "UID FETCH 1:42 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
                "",
                "OK empty",
            ),
        ],
        &[
            PROJECTS,
            (
                "UID FETCH 1:30 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
                concat!(
                    "* 1 FETCH (UID 30 FLAGS () INTERNALDATE \"05-Dec-2026 10:00:00 +0000\" ",
                    "ENVELOPE (NIL \"Moved fixture\" ((NIL NIL \"sender\" \"example.test\")) ",
                    "NIL NIL NIL NIL NIL NIL \"<moved-triage@example.test>\") RFC822.SIZE 250)\r\n"
                ),
                "OK envelope",
            ),
        ],
        &[
            PROJECTS,
            (
                "UID FETCH 30 (UID BODYSTRUCTURE RFC822.SIZE)",
                "* 1 FETCH (UID 30 BODYSTRUCTURE (\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 20 1) RFC822.SIZE 250)\r\n",
                "OK metadata",
            ),
            ("UID FETCH 30 BODY.PEEK[]", &body_response, "OK body"),
        ],
    ])
}
