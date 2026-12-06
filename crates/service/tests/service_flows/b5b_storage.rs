use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{CredentialKind, CredentialTarget, ProtocolKind, SecretStore, SpecialUse};
use mailbox_service::system;
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn mixed_blob_policy_keeps_existing_plaintext_database_and_retains_read_key() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_storage::",
        "mixed_blob_policy_keeps_existing_plaintext_database_and_retains_read_key"
    )) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "storage@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let original = message(&store, &inbox, "Existing local mail", 1);
    let plain = BlobStore::open_app_blobs(&paths)
        .unwrap()
        .put_message_body(original, b"initial plain body")
        .unwrap();
    store.set_message_body_ref(original, &plain).unwrap();
    drop(store);

    let passphrase = Uuid::new_v4().to_string();
    let change = |enabled, phrase: Option<&str>| {
        system::database_encryption_set(request(json!({"enabled":enabled,"passphrase":phrase})))
    };
    let enabled = change(true, Some(&passphrase)).await.unwrap();
    assert_eq!(enabled.database_format, "plaintext");
    assert!(enabled.encrypt_new_blobs);
    let new_blob = BlobStore::open_app_blobs(&paths)
        .unwrap()
        .put_message_body(Uuid::new_v4(), b"encrypted body")
        .unwrap();
    assert!(
        std::fs::read(paths.blob_dir().join(&new_blob))
            .unwrap()
            .starts_with(b"MBX1")
    );

    let disabled = change(false, None).await.unwrap();
    assert_eq!(disabled.database_format, "plaintext");
    assert_eq!((disabled.plaintext_blobs, disabled.encrypted_blobs), (1, 1));
    assert!(disabled.passphrase_configured);
    assert!(!disabled.encrypt_new_blobs);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    assert_eq!(blobs.read(&plain).unwrap(), b"initial plain body");
    assert_eq!(blobs.read(&new_blob).unwrap(), b"encrypted body");
    let plain_after = blobs
        .put_message_body(Uuid::new_v4(), b"new plain body")
        .unwrap();
    assert_eq!(
        std::fs::read(paths.blob_dir().join(plain_after)).unwrap(),
        b"new plain body"
    );
    assert_eq!(
        MailboxStore::open_app_database(&paths)
            .unwrap()
            .message_body_ref(original)
            .unwrap(),
        Some(plain)
    );

    let key = CredentialTarget::new(Uuid::nil(), CredentialKind::DbPassphrase);
    assert_eq!(
        AppSecretStore.get_secret(&key).unwrap().as_deref(),
        Some(passphrase.as_str())
    );
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(&passphrase)
    );
}
