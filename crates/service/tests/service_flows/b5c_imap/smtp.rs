use super::{Imaps, PASSWORD, USER};
use crate::{folder, isolated_profile, request};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mail_parser::MimeHeaders as _;
use mailbox_core::{AccountStatus, CredentialKind, CredentialTarget, SecretStore, SpecialUse};
use mailbox_service::{account, message, platform::AppHost};
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn smtp_probe_rejects_untrusted_cert_and_send_keeps_a_sent_copy() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::smtp::",
        "smtp_probe_rejects_untrusted_cert_and_send_keeps_a_sent_copy"
    )) else {
        return;
    };
    let imap = Imaps::start(&[&[], &[]]);
    let smtp = Imaps::start_with_script(&["reject_probe", "send"], include_str!("smtp_server.py"));
    let store = MailboxStore::open_app_database(&paths).unwrap();
    mailbox_service::start_services(AppHost::headless(), true);
    let prepared = account::account_prepare_add(request(json!({
        "email": USER, "display_name": "Loopback test",
        "incoming_host": "127.0.0.1", "incoming_port": imap.port, "incoming_security": "ssl",
        "outgoing_host": "127.0.0.1", "outgoing_port": smtp.port, "outgoing_security": "ssl"
    })))
    .await
    .unwrap();
    let owner_id = Uuid::parse_str(&prepared.account_id).unwrap();
    let validate = |validate_smtp| {
        account::account_validate_prepared(request(json!({
            "account_id": owner_id, "username": USER, "imap_secret": PASSWORD,
            "validate_smtp": validate_smtp, "smtp_username": " smtp-fixture ", "smtp_secret": "smtp-pass"
        })))
    };
    let imap_secret = CredentialTarget::new(owner_id, CredentialKind::ImapPassword);
    let smtp_secret = CredentialTarget::new(owner_id, CredentialKind::SmtpPassword);
    let rejection = validate(true).await.unwrap_err();
    assert!(rejection.contains("TLS_HANDSHAKE_FAILED"), "{rejection}");
    assert_eq!(
        store.account_by_id(owner_id).unwrap().unwrap().status,
        AccountStatus::NeedsAuth
    );
    assert!(AppSecretStore.get_secret(&imap_secret).unwrap().is_none());
    assert!(AppSecretStore.get_secret(&smtp_secret).unwrap().is_none());
    let validated = validate(false).await.unwrap();
    assert!(validated.imap_ok);
    assert!(validated.smtp_ok.is_none());
    assert!(store.is_account_receive_only(owner_id).unwrap());
    let config = store.account_server_config(owner_id).unwrap().unwrap();
    assert_eq!(config.incoming_username.as_deref(), Some(USER));
    assert_eq!(config.outgoing_username.as_deref(), Some("smtp-fixture"));
    assert_eq!(
        AppSecretStore.get_secret(&imap_secret).unwrap().as_deref(),
        Some(PASSWORD)
    );
    assert!(AppSecretStore.get_secret(&smtp_secret).unwrap().is_none());
    let owner = store.account_by_id(owner_id).unwrap().unwrap();
    let sent_folder = folder(&store, &owner, "Sent", Some(SpecialUse::Sent), None);
    let identity = account::identity_upsert(request(json!({
        "account_id": owner_id, "display_name": "Fixture", "email": USER, "is_default": true
    })))
    .unwrap();
    let send = || {
        message::compose_send(request(json!({
            "account_id": owner_id, "identity_id": identity.identity_id, "apply_signature": false,
            "to": [{"address": "receiver@example.test"}], "subject": "SMTP loopback send",
            "text_body": "SMTP fixture body", "attachments": [{
                "filename": "evidence.txt", "mime_type": "text/plain",
                "content_base64": STANDARD.encode("SMTP attachment payload")
            }]
        })))
    };
    let receive_only = send().await.unwrap_err();
    assert!(receive_only.contains("仅收信"), "{receive_only}");
    store.activate_prepared_account(&config, false).unwrap();
    AppSecretStore
        .set_secret(&smtp_secret, "smtp-pass")
        .unwrap();
    let receipt = send().await.unwrap();
    assert!(receipt.sent_copy_error.is_none());
    let repeat = send().await.unwrap();
    assert_eq!(repeat.receipt_id, receipt.receipt_id);
    assert!(receipt.receipt_id.is_some());
    let wire_id =
        std::fs::read_to_string(smtp.directory.path().join("smtp-message-id.txt")).unwrap();
    assert_eq!(receipt.message_id, wire_id);
    assert_eq!(repeat.message_id, wire_id);
    let local = Uuid::parse_str(&receipt.saved_sent_message_id.unwrap()).unwrap();
    let messages = store
        .list_message_envelopes_by_folder(sent_folder.id, 10, 0)
        .unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, local);
    let reference = store.message_body_ref(local).unwrap().unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let raw = blobs.read(&reference).unwrap();
    let snapshot = mail_parser::MessageParser::default().parse(&raw).unwrap();
    assert_eq!(
        snapshot.message_id(),
        Some(wire_id.trim_matches(['<', '>']))
    );
    assert_eq!(snapshot.body_text(0).unwrap().trim(), "SMTP fixture body");
    let attachment = snapshot.attachment(0).unwrap();
    assert_eq!(attachment.attachment_name(), Some("evidence.txt"));
    assert_eq!(attachment.contents(), b"SMTP attachment payload");
    mailbox_service::shutdown_services();
    smtp.finish();
    imap.finish();
}
