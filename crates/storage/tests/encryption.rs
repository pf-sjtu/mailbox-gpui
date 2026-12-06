//! 数据库加密打开测试。

use mailbox_storage::MailboxStore;

#[test]
fn encrypted_open_reports_unavailable_without_sqlcipher_feature() {
    #[cfg(not(feature = "sqlcipher"))]
    {
        let temp_dir = tempfile::tempdir().expect("temp dir creates");
        let db_path = temp_dir.path().join("mailbox.sqlite");
        let Err(error) = MailboxStore::open_encrypted(&db_path, "secret") else {
            panic!("plain sqlite build should reject encrypted open");
        };

        assert!(error.to_string().contains("SQLCIPHER_UNAVAILABLE"));
    }
}

#[cfg(feature = "sqlcipher")]
#[test]
fn encrypted_database_requires_passphrase() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open_encrypted(&db_path, "secret").expect("encrypted db opens");
    assert_eq!(
        store.schema_version().expect("schema readable"),
        mailbox_storage::SCHEMA_VERSION
    );
    drop(store);

    assert!(MailboxStore::open(&db_path).is_err());

    let reopened =
        MailboxStore::open_encrypted(&db_path, "secret").expect("encrypted db reopens with key");
    assert_eq!(
        reopened.schema_version().expect("schema readable"),
        mailbox_storage::SCHEMA_VERSION
    );
}

#[cfg(feature = "sqlcipher")]
#[test]
fn encrypted_database_rekeys_passphrase() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open_encrypted(&db_path, "old-secret").expect("encrypted db opens");

    store
        .rekey_database("new-secret")
        .expect("encrypted db rekeys");
    drop(store);

    assert!(MailboxStore::open_encrypted(&db_path, "old-secret").is_err());
    assert!(MailboxStore::open_encrypted(&db_path, "new-secret").is_ok());
}

#[test]
fn looks_like_plaintext_sqlite_detects_standard_header() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    MailboxStore::open(&db_path).expect("plaintext db");
    assert!(MailboxStore::looks_like_plaintext_sqlite(&db_path));

    let opaque = temp_dir.path().join("opaque.sqlite");
    std::fs::write(&opaque, b"not-sqlite").expect("opaque file");
    assert!(!MailboxStore::looks_like_plaintext_sqlite(&opaque));
    assert!(!MailboxStore::looks_like_plaintext_sqlite(
        temp_dir.path().join("missing.sqlite")
    ));
}
