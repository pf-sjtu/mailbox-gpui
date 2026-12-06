use super::*;
use mailbox_core::{AppConfig, AppResult, CredentialKind, CredentialTarget};

struct FixtureKey(Option<&'static str>);
impl SecretStore for FixtureKey {
    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>> {
        assert_eq!(target.kind(), CredentialKind::DbPassphrase);
        Ok(self.0.map(str::to_owned))
    }
    fn set_secret(&self, _: &CredentialTarget, _: &str) -> AppResult<()> {
        unreachable!("recovery never writes credentials")
    }
    fn delete_secret(&self, _: &CredentialTarget) -> AppResult<bool> {
        unreachable!("recovery never deletes credentials")
    }
}

#[test]
fn encrypted_physical_wal_copy_keeps_evidence_and_requires_correct_key() {
    const KEY: &str = "recovery-encrypted-fixture-only";
    let work = tempfile::tempdir().unwrap();
    let seed = work.path().join("seed");
    fs::create_dir(&seed).unwrap();
    let store = MailboxStore::open_encrypted(seed.join(DATABASE), KEY).unwrap();
    super::tests::populate(&store);
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;
    config
        .save_to_paths(&AppPaths::from_config_dir(&seed))
        .unwrap();
    let blobs =
        crate::BlobStore::open_with_key(seed.join("blobs"), crate::derive_blob_key(KEY)).unwrap();
    let body = b"encrypted recovery body";
    let body_ref = blobs.put_message_body(uuid::Uuid::new_v4(), body).unwrap();
    store
        .conn
        .execute("UPDATE messages SET body_ref=?1", [&body_ref])
        .unwrap();
    let source = work.path().join("offline");
    fs::create_dir(&source).unwrap();
    let files = inventory(&seed, false).unwrap();
    assert!(files.contains_key(WAL));
    copy_files(&seed, &source, &files).unwrap();
    drop(store);
    for (label, key) in [("missing", None), ("wrong", Some("wrong-fixture-key"))] {
        let case = work.path().join(label);
        assert!(
            recover_copy(
                &source,
                &case,
                &work.path().join("active"),
                &FixtureKey(key)
            )
            .is_err()
        );
        assert_eq!(inventory(&case.join("evidence"), false).unwrap(), files);
        assert!(!case.join(RECOVERY_COMPLETE).exists());
    }
    let case = work.path().join("correct");
    recover_copy(
        &source,
        &case,
        &work.path().join("active"),
        &FixtureKey(Some(KEY)),
    )
    .unwrap();
    assert_eq!(inventory(&source, false).unwrap(), files);
    assert_eq!(inventory(&case.join("evidence"), false).unwrap(), files);
    assert!(!MailboxStore::looks_like_plaintext_sqlite(
        case.join("restored").join(DATABASE)
    ));
    let restored =
        MailboxStore::open_read_only_encrypted(case.join("restored").join(DATABASE), KEY).unwrap();
    let evidence: String = restored
        .conn
        .query_row(
            "SELECT display_name FROM recovery_legacy_identities",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(evidence, "Historical identity");
    let restored_blobs =
        crate::BlobStore::open_decrypting(case.join("restored/blobs"), crate::derive_blob_key(KEY))
            .unwrap();
    assert_eq!(restored_blobs.read(&body_ref).unwrap(), body);
    verify_backup(&case.join("backup"), &FixtureKey(Some(KEY))).unwrap();
}
