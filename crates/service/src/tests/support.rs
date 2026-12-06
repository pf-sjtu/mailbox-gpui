use super::*;

pub(crate) fn live_probe_rfc822(marker: &str) -> String {
    format!(
        "From: probe@mailbox.local\r\nTo: probe@mailbox.local\r\nSubject: {marker}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nmailbox audit probe, safe to delete\r\n"
    )
}

pub(crate) fn live_domain(account: &Account) -> String {
    account
        .email
        .split_once('@')
        .map_or("unknown", |(_, domain)| domain)
        .to_owned()
}

pub(crate) fn live_active_account(store: &MailboxStore, protocol: ProtocolKind) -> Account {
    store
        .list_accounts()
        .expect("accounts")
        .into_iter()
        .find(|account| account.protocol == protocol && account.status == AccountStatus::Active)
        .unwrap_or_else(|| panic!("需要至少一个 Active {protocol:?} 账户"))
}

pub(crate) fn live_imap_client(
    store: &MailboxStore,
    account: &Account,
) -> (
    String,
    String,
    mailbox_core::ImapAuthKind,
    mailbox_backends::AsyncImapClient,
) {
    let server_config =
        crate::sync_commands::load_or_infer_server_config(store, account).expect("server config");
    let credentials = crate::sync_commands::resolve_imap_credentials_fresh(account.id, account)
        .expect("credentials");
    let client = crate::sync_commands::build_imap_client(account.id, &server_config, store)
        .expect("imap client");
    (
        crate::sync_commands::login_username(account, &server_config),
        credentials.secret,
        credentials.secret_kind,
        client,
    )
}

pub(crate) fn account_for_test(email: &str) -> Account {
    Account {
        id: Uuid::new_v4(),
        email: email.to_owned(),
        display_name: "Test".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    }
}

pub(crate) fn attach_rfc822_body(
    store: &MailboxStore,
    paths: &AppPaths,
    message_id: Uuid,
    raw: &str,
) {
    let blobs = BlobStore::open_app_blobs(paths).expect("blobs open");
    let body_ref = blobs
        .put_message_body(message_id, raw.as_bytes())
        .expect("body writes");
    store
        .set_message_body_ref(message_id, &body_ref)
        .expect("body ref");
}

pub(crate) fn folder_for_test(account_id: Uuid, name: &str, special_use: SpecialUse) -> Folder {
    Folder {
        id: Uuid::new_v4(),
        account_id,
        name: name.to_owned(),
        path: name.to_owned(),
        special_use: Some(special_use),
        subscribed: true,
        parent_id: None,
    }
}

pub(crate) fn message_for_test(
    account_id: Uuid,
    folder_id: Uuid,
    subject: &str,
) -> mailbox_core::MessageEnvelope {
    mailbox_core::MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: subject.to_owned(),
        snippet: subject.to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

pub(crate) fn outbound_for_test(address: &str) -> OutboundMessage {
    OutboundMessage {
        from: EmailAddress {
            display_name: None,
            address: address.to_owned(),
        },
        to: vec![EmailAddress {
            display_name: None,
            address: address.to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Subject".to_owned(),
        text_body: "Body".to_owned(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: Vec::new(),
    }
}

#[derive(Debug)]
pub(crate) struct RecordingSecretStore {
    present: RefCell<HashMap<String, String>>,
    deleted: RefCell<Vec<String>>,
}

impl RecordingSecretStore {
    pub(crate) fn empty() -> Self {
        Self {
            present: RefCell::new(HashMap::new()),
            deleted: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn new(account_id: Uuid) -> Self {
        Self {
            present: RefCell::new(
                account_credential_kinds()
                    .iter()
                    .map(|kind| {
                        (
                            CredentialTarget::new(account_id, *kind).canonical_name(),
                            "stored".to_owned(),
                        )
                    })
                    .collect(),
            ),
            deleted: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn with_target(target: &CredentialTarget, secret: &str) -> Self {
        let store = Self::empty();
        store.set_secret(target, secret).expect("secret seeds");
        store
    }

    pub(crate) fn deleted_targets(&self) -> Vec<String> {
        self.deleted.borrow().clone()
    }
}

impl SecretStore for RecordingSecretStore {
    fn set_secret(&self, target: &CredentialTarget, secret: &str) -> mailbox_core::AppResult<()> {
        self.present
            .borrow_mut()
            .insert(target.canonical_name(), secret.to_owned());
        Ok(())
    }

    fn get_secret(&self, target: &CredentialTarget) -> mailbox_core::AppResult<Option<String>> {
        Ok(self.present.borrow().get(&target.canonical_name()).cloned())
    }

    fn delete_secret(&self, target: &CredentialTarget) -> mailbox_core::AppResult<bool> {
        let canonical = target.canonical_name();
        let removed = self.present.borrow_mut().remove(&canonical).is_some();
        if removed {
            self.deleted.borrow_mut().push(canonical);
        }
        Ok(removed)
    }
}

pub(crate) fn prod_writeback_enabled() -> bool {
    std::env::var("MAILBOX_PROD_WRITEBACK").ok().as_deref() == Some("1")
}

pub(crate) fn read_only_policy_config(email: &str) -> AppConfig {
    let mut config = AppConfig::default();
    config.account_policies.insert(
        email.to_owned(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: false,
            allow_read_tests: true,
            allow_automated_tests: false,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: Some("test read-only".to_owned()),
        },
    );
    config
}

pub(crate) fn custom_folder_for_test(account_id: Uuid, name: &str) -> Folder {
    Folder {
        id: Uuid::new_v4(),
        account_id,
        name: name.to_owned(),
        path: name.to_owned(),
        special_use: None,
        subscribed: true,
        parent_id: None,
    }
}
pub(crate) fn map_current_imap_messages_for_test(
    store: &MailboxStore,
    folder: &Folder,
    messages: &[(Uuid, u32)],
) {
    let uid_validity = 1;
    store
        .upsert_imap_folder_state(
            folder.account_id,
            &mailbox_core::ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(uid_validity),
                uid_next: Some(
                    u64::from(messages.iter().map(|(_, uid)| *uid).max().unwrap_or(0)) + 1,
                ),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
    for (message_id, uid) in messages {
        store
            .upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
                account_id: folder.account_id,
                folder_id: folder.id,
                message_id: *message_id,
                uid_validity,
                uid: *uid,
            })
            .unwrap();
    }
}
