use super::*;
use mailbox_core::{AppConfig, AppResult};
use std::cell::{Cell, RefCell};

const OLD: &str = "synthetic-previous-key";
const NEW: &str = "synthetic-next-key";

thread_local! {
    static MOVES_BEFORE_INTERRUPT: Cell<Option<usize>> = const { Cell::new(None) };
}

pub(super) fn after_move() -> Result<(), String> {
    MOVES_BEFORE_INTERRUPT.with(|remaining| match remaining.get() {
        Some(1) => {
            remaining.set(None);
            Err("simulated interruption after filesystem rename".to_owned())
        }
        Some(count) => {
            remaining.set(Some(count - 1));
            Ok(())
        }
        None => Ok(()),
    })
}

#[derive(Default)]
struct Credentials {
    values: RefCell<BTreeMap<String, String>>,
    fail_promotion: Cell<bool>,
    fail_after_promotion: Cell<bool>,
}

impl SecretStore for Credentials {
    fn set_secret(&self, target: &CredentialTarget, secret: &str) -> AppResult<()> {
        if target.account_id().is_nil() && self.fail_promotion.replace(false) {
            return Err(mailbox_core::AppError::validation(
                "TEST_CRASH",
                "simulated interruption before key promotion",
            ));
        }
        self.values
            .borrow_mut()
            .insert(target.canonical_name(), secret.to_owned());
        if target.account_id().is_nil() && self.fail_after_promotion.replace(false) {
            return Err(mailbox_core::AppError::validation(
                "TEST_CRASH",
                "simulated interruption after key promotion",
            ));
        }
        Ok(())
    }
    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>> {
        Ok(self.values.borrow().get(&target.canonical_name()).cloned())
    }
    fn delete_secret(&self, target: &CredentialTarget) -> AppResult<bool> {
        Ok(self
            .values
            .borrow_mut()
            .remove(&target.canonical_name())
            .is_some())
    }
}

fn fixture(root: &Path, next_key: Option<&str>) -> (PathBuf, PathBuf, Credentials) {
    let active = root.join("active");
    let offline = root.join("offline");
    let candidate = root.join("candidate");
    let config = AppPaths::from_config_dir(&active);
    let mut app = AppConfig::default();
    app.database_encryption.enabled = true;
    app.save_to_paths(&config).unwrap();
    let store = MailboxStore::open_encrypted(config.database_file(), OLD).unwrap();
    store.conn.execute_batch(
        "CREATE TABLE fixture_data (secret TEXT NOT NULL); INSERT INTO fixture_data VALUES ('retained');"
    ).unwrap();
    let blobs =
        crate::BlobStore::open_with_key(config.blob_dir(), crate::derive_blob_key(OLD)).unwrap();
    blobs
        .put_message_body(Uuid::new_v4(), b"fixture body")
        .unwrap();
    drop(store);
    fs::create_dir(&offline).unwrap();
    copy_files(&active, &offline, &inventory(&active, false).unwrap()).unwrap();
    crate::migrate_storage_encryption_from_offline_copy(
        &offline,
        &candidate,
        &active,
        Some(OLD),
        next_key,
    )
    .unwrap();
    let creds = Credentials::default();
    creds.set_secret(&active_key(), OLD).unwrap();
    (active, candidate, creds)
}

#[test]
fn interrupted_switch_preserves_original_and_can_roll_back() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), Some(NEW));
    let original = inventory(&root, false).unwrap();
    creds.fail_promotion.set(true);
    assert!(start(&root, &candidate, Some(NEW), &creds).is_err());
    assert!(root.join(JOURNAL).is_file());
    assert!(MailboxStore::verify_encrypted_database(root.join(DATABASE), NEW).is_ok());
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(OLD)
    );
    assert_eq!(rollback(&root, &creds).unwrap().phase, Phase::RolledBack);
    assert_eq!(inventory(&root, false).unwrap(), original);
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(OLD)
    );
}

#[test]
fn candidate_cannot_overwrite_a_changed_active_profile() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), Some(NEW));
    let mut settings =
        serde_json::from_slice::<serde_json::Value>(&fs::read(root.join(SETTINGS)).unwrap())
            .unwrap();
    settings["changed_after_backup"] = true.into();
    fs::write(root.join(SETTINGS), serde_json::to_vec(&settings).unwrap()).unwrap();
    let before = inventory(&root, false).unwrap();
    assert!(start(&root, &candidate, Some(NEW), &creds).is_err());
    assert!(!root.join(JOURNAL).exists());
    assert_eq!(inventory(&root, false).unwrap(), before);
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(OLD)
    );
}

#[test]
fn interruption_between_files_resumes_idempotently_and_finish_preserves_old_files() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), Some(NEW));
    let original = inventory(&root, false).unwrap();
    MOVES_BEFORE_INTERRUPT.with(|remaining| remaining.set(Some(1)));
    assert!(run(&root, "activate", Some(&candidate), Some(NEW), &creds).is_err());
    assert!(pending(&root).unwrap());
    assert!(!root.join(DATABASE).exists());
    let state = read_state(&root).unwrap().unwrap();
    let previous = root
        .join(HISTORY)
        .join(state.id.to_string())
        .join("previous");
    assert!(previous.join(DATABASE).exists());
    assert!(
        create_storage_backup_with_credentials(
            &AppPaths::from_config_dir(&root),
            &temp.path().join("blocked"),
            &creds,
        )
        .is_err()
    );
    assert_eq!(
        run(&root, "resume", None, None, &creds).unwrap()["phase"],
        "activated"
    );
    assert_eq!(
        run(&root, "resume", None, None, &creds).unwrap()["phase"],
        "activated"
    );
    assert!(!pending(&root).unwrap());
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(NEW)
    );
    assert!(MailboxStore::verify_encrypted_database(root.join(DATABASE), NEW).is_ok());
    assert_eq!(inventory(&previous, false).unwrap(), original);

    assert_eq!(
        run(&root, "finish", None, None, &creds).unwrap()["phase"],
        "finished"
    );
    assert_eq!(
        run(&root, "status", None, None, &creds).unwrap()["phase"],
        "idle"
    );
    assert!(creds.get_secret(&staged_key(state.id)).unwrap().is_none());
    assert!(
        creds
            .get_secret(&staged_key(state.next_key))
            .unwrap()
            .is_none()
    );
    assert_eq!(inventory(&previous, false).unwrap(), original);
}

#[test]
fn rollback_after_activation_rejects_new_data() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), Some(NEW));
    start(&root, &candidate, Some(NEW), &creds).unwrap();
    let installed = MailboxStore::open_encrypted(root.join(DATABASE), NEW).unwrap();
    installed
        .conn
        .execute_batch("INSERT INTO fixture_data VALUES ('after migration')")
        .unwrap();
    drop(installed);
    let now = inventory(&root, false).unwrap();
    assert!(rollback(&root, &creds).is_err());
    assert_eq!(inventory(&root, false).unwrap(), now);
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(NEW)
    );
    assert!(!pending(&root).unwrap());
}

#[test]
fn plaintext_activation_can_roll_back_after_an_interrupted_reverse_move() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), None);
    let original = inventory(&root, false).unwrap();
    start(&root, &candidate, None, &creds).unwrap();
    assert!(MailboxStore::looks_like_plaintext_sqlite(
        root.join(DATABASE)
    ));
    assert!(creds.get_secret(&active_key()).unwrap().is_none());
    MOVES_BEFORE_INTERRUPT.with(|remaining| remaining.set(Some(2)));
    assert!(rollback(&root, &creds).is_err());
    assert!(pending(&root).unwrap());
    assert_eq!(rollback(&root, &creds).unwrap().phase, Phase::RolledBack);
    assert_eq!(rollback(&root, &creds).unwrap().phase, Phase::RolledBack);
    assert_eq!(inventory(&root, false).unwrap(), original);
    assert!(MailboxStore::verify_encrypted_database(root.join(DATABASE), OLD).is_ok());
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(OLD)
    );
}

#[test]
fn retry_will_not_overwrite_credentials_changed_after_interruption() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), Some(NEW));
    creds.fail_promotion.set(true);
    assert!(run(&root, "activate", Some(&candidate), Some(NEW), &creds).is_err());
    creds
        .set_secret(&active_key(), "changed-by-operator")
        .unwrap();
    let before = inventory(&root, false).unwrap();
    assert!(run(&root, "resume", None, None, &creds).is_err());
    assert!(run(&root, "rollback", None, None, &creds).is_err());
    assert!(pending(&root).unwrap());
    assert_eq!(inventory(&root, false).unwrap(), before);
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some("changed-by-operator")
    );
}

#[test]
fn already_promoted_key_can_resume_before_committed_journal_write() {
    let temp = tempfile::tempdir().unwrap();
    let (root, candidate, creds) = fixture(temp.path(), Some(NEW));
    creds.fail_after_promotion.set(true);
    assert!(run(&root, "activate", Some(&candidate), Some(NEW), &creds).is_err());
    assert!(pending(&root).unwrap());
    assert_eq!(
        creds.get_secret(&active_key()).unwrap().as_deref(),
        Some(NEW)
    );
    assert_eq!(
        run(&root, "resume", None, None, &creds).unwrap()["phase"],
        "activated"
    );
    assert!(!pending(&root).unwrap());
}

#[test]
fn unreadable_journal_cannot_be_treated_as_idle() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(JOURNAL), b"{").unwrap();
    assert!(storage_encryption_switch_pending(temp.path()).is_err());
    assert!(run(temp.path(), "status", None, None, &Credentials::default()).is_err());
}

#[test]
fn holding_the_runtime_lock_blocks_activation_before_any_journal_write() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let _lock = lock_backup_source(root).unwrap();
    let error = run(
        root,
        "activate",
        Some(&root.join("unused-backup")),
        None,
        &Credentials::default(),
    )
    .unwrap_err();
    assert!(error.contains("退出 Mailbox"), "{error}");
    assert_eq!(
        run(root, "status", None, None, &Credentials::default()).unwrap()["phase"],
        "idle"
    );
    assert!(!root.join(JOURNAL).exists());
}
