use super::{SaveControl, save_cached_attachment_to, with_cached_blob};
use mailbox_core::{
    Account, AccountStatus, AppConfig, AppError, AppPaths, AppResult, AuthType, CredentialKind,
    CredentialTarget, EmailAddress, Folder, MessageEnvelope, ProtocolKind, SecretStore, SpecialUse,
};
use mailbox_storage::AppSecretStore;
use mailbox_storage::{BlobStore, MailboxStore, derive_blob_key};
use std::{fs, path::PathBuf};
use uuid::Uuid;

const RAW_MIME: &[u8] = b"MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n\
--x\r\nContent-Type: text/plain\r\n\r\nFixture\r\n\
--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=duplicate.bin\r\n\
Content-Transfer-Encoding: base64\r\n\r\nZGVjb3k=\r\n\
--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=duplicate.bin\r\n\
Content-Transfer-Encoding: base64\r\n\r\nc2VsZWN0ZWQ=\r\n--x--\r\n";

struct FixtureCredential(CredentialTarget);

impl FixtureCredential {
    fn new() -> Self {
        let target = CredentialTarget::new(Uuid::new_v4(), CredentialKind::DbPassphrase);
        assert!(AppSecretStore.get_secret(&target).unwrap().is_none());
        Self(target)
    }
}

impl Drop for FixtureCredential {
    fn drop(&mut self) {
        let _ = AppSecretStore.delete_secret(&self.0);
    }
}

impl SecretStore for FixtureCredential {
    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>> {
        assert!(target.account_id().is_nil());
        assert_eq!(target.kind(), CredentialKind::DbPassphrase);
        AppSecretStore.get_secret(&self.0)
    }

    fn set_secret(&self, _target: &CredentialTarget, _secret: &str) -> AppResult<()> {
        unreachable!("附件保存入口只能读取凭据")
    }

    fn delete_secret(&self, _target: &CredentialTarget) -> AppResult<bool> {
        unreachable!("附件保存入口不能删除凭据")
    }
}

fn seed_encrypted_message(paths: &AppPaths, passphrase: &str) -> (Uuid, PathBuf) {
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;
    config.save_to_paths(paths).unwrap();
    let database = MailboxStore::open_encrypted(paths.database_file(), passphrase).unwrap();
    let account = Account {
        id: Uuid::new_v4(),
        email: "reader@example.test".into(),
        display_name: "fixture".into(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".into(),
        path: "INBOX".into(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.test".into(),
        },
        subject: "fixture".into(),
        snippet: String::new(),
        seen: true,
        flagged: false,
        pinned: false,
        has_attachment: true,
        date_epoch: Some(7),
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    database.insert_account(&account).unwrap();
    database.insert_folder(&folder).unwrap();
    database.insert_message_envelope(&message).unwrap();
    let blobs = BlobStore::open_with_key(paths.blob_dir(), derive_blob_key(passphrase)).unwrap();
    let reference = blobs.put_message_body(message.id, RAW_MIME).unwrap();
    database
        .set_message_body_ref(message.id, &reference)
        .unwrap();
    (message.id, paths.blob_dir().join(reference))
}

#[test]
fn encrypted_cached_attachment_uses_only_memory_credentials() {
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(root.path().join("profile"));
    let output = root.path().join("exports");
    fs::create_dir(&output).unwrap();
    let passphrase = Uuid::new_v4().to_string();
    let (message, blob_file) = seed_encrypted_message(&paths, &passphrase);
    let database_file = paths.database_file();
    let database_before = fs::read(&database_file).unwrap();
    let blob_before = fs::read(&blob_file).unwrap();
    assert!(!database_before.starts_with(b"SQLite format 3\0"));
    assert!(blob_before.starts_with(b"MBX1"));

    let fixture = FixtureCredential::new();
    let save = || {
        with_cached_blob(&paths, &fixture, message, |blobs, reference| {
            save_cached_attachment_to(
                blobs,
                reference,
                "duplicate.bin",
                Some(1),
                &SaveControl::unlocked_for_test(),
                &output,
            )
        })
    };
    let assert_rejected = |result| {
        assert!(
            matches!(result, Err(AppError::Validation { code, .. }) if code == "ATTACHMENT_UNAVAILABLE")
        );
        assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
    };
    assert_rejected(save());
    AppSecretStore
        .set_secret(&fixture.0, &Uuid::new_v4().to_string())
        .unwrap();
    assert_rejected(save());
    AppSecretStore.set_secret(&fixture.0, &passphrase).unwrap();
    assert_eq!(fs::read(save().unwrap()).unwrap(), b"selected");
    assert_eq!(fs::read_dir(&output).unwrap().count(), 1);
    assert_eq!(fs::read(&database_file).unwrap(), database_before);
    assert_eq!(fs::read(&blob_file).unwrap(), blob_before);
    assert!(AppSecretStore.delete_secret(&fixture.0).unwrap());
    assert!(AppSecretStore.get_secret(&fixture.0).unwrap().is_none());
}
