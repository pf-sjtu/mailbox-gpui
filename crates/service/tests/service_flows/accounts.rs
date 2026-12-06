use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{CredentialKind, CredentialTarget, ProtocolKind, SecretStore, SpecialUse};
use mailbox_service::account as accounts;
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn compose_resources_persist_by_account_and_render_missing_variables() {
    let Some(paths) = isolated_profile(
        "accounts::compose_resources_persist_by_account_and_render_missing_variables",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "author@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "other@example.test", ProtocolKind::ImapSmtp);
    let signature = accounts::signature_upsert(request(json!({"account_id": owner.id, "name": "Work", "text_body": "Regards, Author", "html_body": "<p>Regards, Author</p>"}))).unwrap();
    let identity = accounts::identity_upsert(request(json!({"account_id": owner.id, "display_name": "Author", "email": owner.email, "is_default": true, "signature_id": signature.signature_id}))).unwrap();
    let identities = accounts::identity_list(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(identities.len(), 1);
    assert_eq!(
        identities[0].signature_id.as_deref(),
        Some(signature.signature_id.as_str())
    );
    let signatures = accounts::signature_list(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(signatures[0].text_body, "Regards, Author");
    assert!(
        accounts::signature_list(request(json!({"account_id": other.id})))
            .await
            .unwrap()
            .is_empty()
    );
    let template = accounts::template_upsert(request(json!({"account_id": owner.id, "name": "Follow up", "subject": "Update {{customer}}", "text_body": "Ticket {{ticket}}", "html_body": "<p>{{customer}}</p>"}))).unwrap();
    assert_eq!(
        accounts::template_list(request(json!({"account_id": owner.id})))
            .await
            .unwrap()[0]
            .template_id,
        template.template_id
    );
    assert!(
        accounts::template_list(request(json!({"account_id": other.id})))
            .await
            .unwrap()
            .is_empty()
    );
    let rendered = accounts::template_render(request(
        json!({"template_id": template.template_id, "variables": {"customer": "Ada"}}),
    ))
    .await
    .unwrap();
    assert_eq!(rendered.subject, "Update Ada");
    assert_eq!(rendered.html_body.as_deref(), Some("<p>Ada</p>"));
    assert_eq!(rendered.unresolved_variables, ["ticket"]);
    assert!(
        accounts::template_render(request(
            json!({"template_id": Uuid::new_v4(), "variables": {}})
        ))
        .await
        .is_err()
    );
    let error = accounts::identity_delete(request(json!({"identity_id": identity.identity_id})))
        .unwrap_err();
    assert!(error.contains("LAST_IDENTITY_CANNOT_BE_DELETED"));
    let secondary = accounts::identity_upsert(request(json!({"account_id": owner.id, "display_name": "Secondary", "email": "alias@example.test", "is_default": false}))).unwrap();
    accounts::identity_delete(request(json!({"identity_id": secondary.identity_id}))).unwrap();
    let remaining = accounts::identity_list(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].identity_id, identity.identity_id);
}

#[tokio::test]
async fn prepared_account_retains_manual_endpoints_when_credentials_fail_validation() {
    let Some(paths) = isolated_profile(
        "accounts::prepared_account_retains_manual_endpoints_when_credentials_fail_validation",
    ) else {
        return;
    };
    let configured = || {
        request(json!({
            "email": "  PREPARED@example.test  ", "display_name": "Fixture",
            "incoming_host": "127.0.0.1", "incoming_port": 1993, "incoming_security": "ssl",
            "outgoing_host": "127.0.0.1", "outgoing_port": 1465, "outgoing_security": "ssl"
        }))
    };
    let prepared = accounts::account_prepare_add(configured()).await.unwrap();
    assert!(prepared.created);
    let id = Uuid::parse_str(&prepared.account_id).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = store.account_by_id(id).unwrap().unwrap();
    assert_eq!(owner.email, "prepared@example.test");
    assert_eq!(owner.status, mailbox_core::AccountStatus::NeedsAuth);
    let endpoints = store.account_server_config(id).unwrap().unwrap();
    assert_eq!(endpoints.source, "manual_override");
    assert_eq!(
        (endpoints.incoming.port, endpoints.outgoing.port),
        (1993, 1465)
    );
    assert!(store.list_identities(id).unwrap()[0].is_default);
    let result = accounts::account_validate_prepared(request(json!({
        "account_id": id, "username": "", "imap_secret": "", "validate_smtp": true
    })))
    .await;
    let Err(error) = result else {
        panic!("空口令不可启用账户");
    };
    assert!(error.contains("用户名和密码"), "{error}");
    assert!(
        AppSecretStore
            .get_secret(&CredentialTarget::new(id, CredentialKind::ImapPassword))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        store.account_by_id(id).unwrap().unwrap().status,
        mailbox_core::AccountStatus::NeedsAuth
    );
    assert_eq!(store.account_server_config(id).unwrap().unwrap(), endpoints);
}

#[tokio::test]
async fn account_removal_clears_only_owned_credentials_and_unshared_files() {
    let Some(paths) = isolated_profile(
        "accounts::account_removal_clears_only_owned_credentials_and_unshared_files",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let remove = account(&store, "remove@example.test", ProtocolKind::ImapSmtp);
    let retain = account(&store, "retain@example.test", ProtocolKind::ImapSmtp);
    let removed_target = CredentialTarget::new(remove.id, CredentialKind::ImapPassword);
    let retained_target = CredentialTarget::new(retain.id, CredentialKind::ImapPassword);
    for target in [&removed_target, &retained_target] {
        AppSecretStore
            .set_secret(target, "fixture-password")
            .unwrap();
    }
    let removed_folder = folder(&store, &remove, "INBOX", Some(SpecialUse::Inbox), None);
    let retained_folder = folder(&store, &retain, "INBOX", Some(SpecialUse::Inbox), None);
    let shared_first = message(&store, &removed_folder, "shared primary", 1);
    let shared_second = message(&store, &retained_folder, "shared survivor", 2);
    let unique = message(&store, &removed_folder, "unique body", 3);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let shared = blobs
        .put_message_body(shared_first, b"shared body")
        .unwrap();
    let exclusive = blobs.put_message_body(unique, b"exclusive body").unwrap();
    store.set_message_body_ref(shared_first, &shared).unwrap();
    store.set_message_body_ref(shared_second, &shared).unwrap();
    store.set_message_body_ref(unique, &exclusive).unwrap();
    for (owner, id) in [
        (remove.id, shared_first),
        (remove.id, unique),
        (retain.id, shared_second),
    ] {
        store
            .upsert_search_document_full(owner, id, "", "fixturetoken", "")
            .unwrap();
    }

    let renamed = accounts::account_update_profile(request(json!({
        "account_id": remove.id, "display_name": "Fixture removal"
    })))
    .unwrap();
    assert_eq!(renamed.display_name, "Fixture removal");
    let disabled = accounts::account_set_status(request(json!({
        "account_id": remove.id, "status": "disabled"
    })))
    .unwrap();
    assert_eq!(disabled.status, "disabled");
    accounts::account_reorder(request(json!({"account_ids": [retain.id, remove.id]}))).unwrap();
    let ids: Vec<_> = accounts::account_list()
        .await
        .unwrap()
        .into_iter()
        .map(|account| account.account_id)
        .collect();
    assert_eq!(ids, [retain.id.to_string(), remove.id.to_string()]);

    let removed = accounts::account_remove(request(json!({"account_id": remove.id})))
        .await
        .unwrap();
    assert_eq!(removed.account_id, remove.id.to_string());
    assert!(
        removed
            .removed_credentials
            .iter()
            .any(|name| name == "imap_password")
    );
    assert!(
        AppSecretStore
            .get_secret(&removed_target)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        AppSecretStore
            .get_secret(&retained_target)
            .unwrap()
            .as_deref(),
        Some("fixture-password")
    );
    assert!(store.account_by_id(remove.id).unwrap().is_none());
    assert_eq!(
        store.search_messages("fixturetoken").unwrap(),
        [shared_second]
    );
    assert!(paths.blob_dir().join(shared).is_file());
    assert!(!paths.blob_dir().join(exclusive).exists());
}

#[test]
fn account_proxy_preserves_original_secret_when_editing_and_clears_it_on_delete() {
    let Some(paths) = isolated_profile(
        "accounts::account_proxy_preserves_original_secret_when_editing_and_clears_it_on_delete",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "proxy@example.test", ProtocolKind::ImapSmtp);
    let set = |host: &str, secret: Option<&str>| {
        accounts::account_proxy_set(request(json!({
            "account_id": owner.id, "proxy_kind": "socks5", "host": host, "port": 9999,
            "username": "fixture", "password": secret
        })))
    };
    let get = || accounts::account_proxy_get(request(json!({"account_id": owner.id}))).unwrap();
    assert!(get().is_none());
    let first = set("127.0.0.1", Some("proxy-fixture-secret")).unwrap();
    assert!(first.has_password);
    assert!(
        !serde_json::to_string(&first)
            .unwrap()
            .contains("proxy-fixture-secret")
    );
    let edited = set("localhost", None).unwrap();
    assert!(edited.has_password);
    assert_eq!(get().unwrap().host, "localhost");
    let target = CredentialTarget::new(owner.id, CredentialKind::ProxyPassword);
    assert_eq!(
        AppSecretStore.get_secret(&target).unwrap().as_deref(),
        Some("proxy-fixture-secret")
    );
    accounts::account_proxy_clear(request(json!({"account_id": owner.id}))).unwrap();
    assert!(get().is_none());
    assert!(AppSecretStore.get_secret(&target).unwrap().is_none());
}
