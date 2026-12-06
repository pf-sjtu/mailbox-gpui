use super::*;
use std::{cell::RefCell, collections::HashMap};

thread_local! { static CRASH_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub(super) fn crash_after_commit() {
    assert!(
        !CRASH_COMMIT.with(|crash| crash.replace(false)),
        "simulated exit after SQLite commit"
    );
}

struct CrashSecrets {
    values: RefCell<HashMap<String, String>>,
    crash_account: Uuid,
    crash: std::cell::Cell<bool>,
    crash_stage_access: std::cell::Cell<bool>,
    fail_delete_staged: std::cell::Cell<bool>,
    fail_refresh_block_write: std::cell::Cell<bool>,
}

impl SecretStore for CrashSecrets {
    fn get_secret(&self, target: &CredentialTarget) -> mailbox_core::AppResult<Option<String>> {
        Ok(self.values.borrow().get(&target.canonical_name()).cloned())
    }
    fn set_secret(&self, target: &CredentialTarget, value: &str) -> mailbox_core::AppResult<()> {
        if target.kind() == CredentialKind::OAuthRefreshBlock
            && self.fail_refresh_block_write.replace(false)
        {
            return Err(mailbox_core::AppError::validation(
                "FIXTURE_WRITE",
                "simulated keyring write failure",
            ));
        }
        if target.account_id() != self.crash_account
            && target.kind() == CredentialKind::OAuthAccess
            && self.crash_stage_access.replace(false)
        {
            panic!("simulated exit before staging returned access token");
        }
        self.values
            .borrow_mut()
            .insert(target.canonical_name(), value.to_owned());
        assert!(
            !(target.account_id() == self.crash_account && self.crash.replace(false)),
            "simulated process exit after live credential write"
        );
        Ok(())
    }
    fn delete_secret(&self, target: &CredentialTarget) -> mailbox_core::AppResult<bool> {
        if target.account_id() != self.crash_account && self.fail_delete_staged.replace(false) {
            return Err(mailbox_core::AppError::validation(
                "FIXTURE_DELETE",
                "simulated cleanup failure",
            ));
        }
        Ok(self
            .values
            .borrow_mut()
            .remove(&target.canonical_name())
            .is_some())
    }
}

fn setup() -> (
    tempfile::TempDir,
    AppPaths,
    MailboxStore,
    AccountServerConfig,
    CrashSecrets,
) {
    let temp = tempfile::tempdir().expect("temp profile");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let id = Uuid::new_v4();
    store
        .insert_account(&Account {
            id,
            email: "fixture@example.invalid".into(),
            display_name: "fixture".into(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::Password,
            status: AccountStatus::NeedsAuth,
        })
        .expect("account");
    let server = mailbox_core::MailServerPreset {
        host: "fixture.invalid".into(),
        port: 993,
        security: mailbox_core::SocketSecurity::Ssl,
    };
    let config = AccountServerConfig {
        account_id: id,
        source: "fixture".into(),
        domain: "example.invalid".into(),
        incoming: server.clone(),
        outgoing: server,
        auth_hint: String::new(),
        incoming_username: None,
        outgoing_username: None,
    };
    store.upsert_account_server_config(&config).expect("config");
    let secrets = CrashSecrets {
        values: RefCell::new(HashMap::from([(
            CredentialTarget::new(id, CredentialKind::ImapPassword).canonical_name(),
            "previous-private".into(),
        )])),
        crash_account: id,
        crash: std::cell::Cell::new(true),
        crash_stage_access: std::cell::Cell::new(false),
        fail_delete_staged: std::cell::Cell::new(false),
        fail_refresh_block_write: std::cell::Cell::new(false),
    };
    (temp, paths, store, config, secrets)
}

fn assert_minimal_receipt(paths: &AppPaths, account: Uuid) {
    let bytes = std::fs::read_to_string(
        journal_io::directory(paths)
            .join("last_completed")
            .join(format!("{account}.json")),
    )
    .expect("receipt");
    let json: serde_json::Value = serde_json::from_str(&bytes).expect("JSON");
    let keys: std::collections::BTreeSet<_> = json
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        std::collections::BTreeSet::from(["version", "account_id", "id", "kind", "phase"])
    );
    for forbidden in [
        "fixture@example.invalid",
        "fixture",
        "fixture.invalid",
        "legacy-login-private",
        "previous-private",
        "next-private",
        "smtp-private",
    ] {
        assert!(
            !bytes.contains(forbidden),
            "receipt must omit email, display name, server, username and secrets"
        );
    }
}
