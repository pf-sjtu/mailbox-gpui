use super::*;

#[test]
fn hard_linked_destination_is_never_overwritten() {
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("offline");
    fixture(&source);
    let before = inventory(&source, false).unwrap();
    let destination = work.path().join("hard-linked-output");
    fs::hard_link(source.join(DATABASE), &destination).unwrap();
    assert!(
        recover_copy(
            &source,
            &destination,
            &work.path().join("active"),
            &AppSecretStore
        )
        .is_err()
    );
    assert_eq!(inventory(&source, false).unwrap(), before);
    #[cfg(windows)]
    assert!(
        recover_copy(
            &source,
            &work.path().join("ACTIVE"),
            &work.path().join("active"),
            &AppSecretStore
        )
        .is_err()
    );
}

fn fixture(source: &Path) {
    fs::create_dir(source).unwrap();
    fs::create_dir(source.join("blobs")).unwrap();
    fs::write(source.join("blobs/shared"), b"preserved body").unwrap();
    let store = MailboxStore::open(source.join(DATABASE)).unwrap();
    populate(&store);
}

pub(super) fn populate(store: &MailboxStore) {
    store.conn.execute_batch("PRAGMA foreign_keys=OFF;
        INSERT INTO accounts(id,email,display_name,protocol,auth_type,status) VALUES('a','a@example.test','a','ImapSmtp','Password','active');
        INSERT INTO folders(id,account_id,name,path) VALUES('f','a','Inbox','INBOX');
        INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet,body_ref) VALUES('m','a','f','a@example.test','subject','snippet','shared');
        INSERT INTO identities(id,account_id,display_name,reply_to_address,is_default,created_at) VALUES('orphan','missing','Historical identity','reply@example.test',1,'2020-01-01 00:00:00');").unwrap();
}

#[test]
fn recovery_keeps_source_and_produces_verified_archive_and_restore() {
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("offline");
    fixture(&source);
    let before = inventory(&source, false).unwrap();
    let case = work.path().join("case");
    recover_copy(&source, &case, &work.path().join("active"), &AppSecretStore).unwrap();
    assert_eq!(inventory(&source, false).unwrap(), before);
    assert_eq!(inventory(&case.join("evidence"), false).unwrap(), before);
    let manifest = verify_backup(&case.join("backup"), &AppSecretStore).unwrap();
    let seal: FileDigest =
        serde_json::from_reader(File::open(case.join(RECOVERY_COMPLETE)).unwrap()).unwrap();
    assert_eq!(seal, digest(&case.join("recovery.json")).unwrap());
    let plan: serde_json::Value =
        serde_json::from_reader(File::open(case.join("recovery.json")).unwrap()).unwrap();
    for (field, path) in [
        ("source_manifest", case.join(EVIDENCE_MANIFEST)),
        ("backup_manifest", case.join("backup").join(MANIFEST)),
        ("restored_database", case.join("restored").join(DATABASE)),
    ] {
        assert_eq!(
            plan[field],
            serde_json::to_value(digest(&path).unwrap()).unwrap()
        );
    }
    assert_eq!(manifest.referenced_blobs, 1);
    assert!(case.join("restored").join(RESTORE_COMPLETE).exists());
    let restored = MailboxStore::open_read_only(case.join("restored").join(DATABASE)).unwrap();
    let rows: u64 = restored
        .conn
        .query_row("SELECT COUNT(*) FROM identities", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    let archived: (String, String, String) = restored
        .conn
        .query_row(
            "SELECT id,display_name,reply_to_address FROM recovery_legacy_identities",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        archived,
        (
            "orphan".into(),
            "Historical identity".into(),
            "reply@example.test".into()
        )
    );
}

#[test]
fn refuses_key_dependency_and_other_foreign_keys_without_publishing() {
    for extra in [
        "INSERT INTO crypto_keys(id,account_id,identity_id,email,normalized_email,kind,fingerprint,trust_level) VALUES('k','a','orphan','a@example.test','a@example.test','pgp','key','trusted');",
        "PRAGMA foreign_keys=OFF; INSERT INTO folders(id,account_id,name,path) VALUES('bad','missing','Bad','Bad');",
        "CREATE TRIGGER unexpected_identity_delete AFTER DELETE ON identities BEGIN UPDATE messages SET subject='changed'; END;",
    ] {
        let work = tempfile::tempdir().unwrap();
        let source = work.path().join("offline");
        fixture(&source);
        let conn = Connection::open(source.join(DATABASE)).unwrap();
        conn.execute_batch(extra).unwrap();
        drop(conn);
        let before = inventory(&source, false).unwrap();
        let case = work.path().join("case");
        assert!(
            recover_copy(&source, &case, &work.path().join("active"), &AppSecretStore).is_err()
        );
        assert_eq!(inventory(&source, false).unwrap(), before);
        assert_eq!(inventory(&case.join("evidence"), false).unwrap(), before);
        assert!(!case.join(RECOVERY_COMPLETE).exists());
        assert!(!case.join("backup").join(BACKUP_COMPLETE).exists());
    }
}

#[test]
fn readonly_source_files_are_not_opened_as_sqlite_or_modified() {
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("offline");
    fixture(&source);
    let path = source.join(DATABASE);
    let original_permission = fs::metadata(&path).unwrap().permissions();
    let mut permission = original_permission.clone();
    permission.set_readonly(true);
    fs::set_permissions(&path, permission).unwrap();
    let before = inventory(&source, false).unwrap();
    recover_copy(
        &source,
        &work.path().join("case"),
        &work.path().join("active"),
        &AppSecretStore,
    )
    .unwrap();
    assert_eq!(inventory(&source, false).unwrap(), before);
    assert!(!source.join("mailbox.sqlite-shm").exists());
    assert!(!source.join("runtime.lock").exists());
    fs::set_permissions(&path, original_permission).unwrap();
}

#[test]
fn refuses_active_or_nested_paths_and_running_source() {
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("offline");
    fixture(&source);
    let active = work.path().join("active");
    assert!(recover_copy(&source, &source.join("nested"), &active, &AppSecretStore).is_err());
    assert!(recover_copy(&source, &work.path().join("case"), &source, &AppSecretStore).is_err());
    let lock = File::create(source.join("runtime.lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(
        recover_copy(
            &source,
            &work.path().join("locked"),
            &active,
            &AppSecretStore
        )
        .is_err()
    );
    drop(lock);
    recover_copy(
        &source,
        &work.path().join("unlocked"),
        &active,
        &AppSecretStore,
    )
    .unwrap();
}

#[test]
fn missing_blob_preserves_evidence_but_fails_strict_backup() {
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("offline");
    fixture(&source);
    fs::remove_file(source.join("blobs/shared")).unwrap();
    let case = work.path().join("case");
    assert!(recover_copy(&source, &case, &work.path().join("active"), &AppSecretStore).is_err());
    assert!(case.join(EVIDENCE_MANIFEST).exists());
    assert!(!case.join(RECOVERY_COMPLETE).exists());
    assert!(!case.join("backup").join(BACKUP_COMPLETE).exists());
}
