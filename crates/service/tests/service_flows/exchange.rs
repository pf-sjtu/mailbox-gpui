use super::{
    account, folder, isolated_profile, message,
    profile::{isolated_profile_with_options, isolated_profile_with_path_args},
    request,
};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use mailbox_core::{
    Account, AccountServerConfig, AccountStatus, AppConfig, AppPaths, CredentialKind,
    CredentialTarget, MailServerPreset, ProtocolKind, SecretStore, SocketSecurity, SpecialUse,
    SyncPreferences,
};
use mailbox_service::{message as mail, outbox_worker, platform::AppHost, sync_commands};
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::json;
use std::{
    fs,
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[path = "exchange/charset_repair.rs"]
mod charset_repair;
#[path = "exchange/empty_folder.rs"]
mod empty_folder;
#[path = "exchange/outbox_move.rs"]
mod outbox_move;
#[path = "exchange/preview.rs"]
mod preview;

const EMAIL: &str = "exchange-fixture@example.test";
const PASSWORD: &str = "synthetic-ews-password";
const MESSAGE: &str = r#"<t:Message><t:ItemId Id="item-original" ChangeKey="original-key"/><t:Subject>Fixture Exchange mail</t:Subject><t:DateTimeReceived>2026-01-01T00:00:00Z</t:DateTimeReceived><t:InternetMessageId>&lt;exchange.fixture@example.test&gt;</t:InternetMessageId><t:IsRead>false</t:IsRead><t:From><t:Mailbox><t:Name>Fixture Sender</t:Name><t:EmailAddress>sender@example.test</t:EmailAddress></t:Mailbox></t:From><t:ToRecipients><t:Mailbox><t:EmailAddress>exchange-fixture@example.test</t:EmailAddress></t:Mailbox></t:ToRecipients></t:Message>"#;
type Calls = Arc<Mutex<Vec<&'static str>>>;

fn soap(operation: &str, payload: &str) -> String {
    format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types"><s:Body><m:{operation}Response><m:ResponseMessages><m:{operation}ResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>{payload}</m:{operation}ResponseMessage></m:ResponseMessages></m:{operation}Response></s:Body></s:Envelope>"#
    )
}

fn attachment_mime_fixture() -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let raw = concat!(
        "From: sender@example.test\r\nTo: exchange-fixture@example.test\r\n",
        "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=outer\r\n\r\n",
        "--outer\r\nContent-Type: multipart/related; boundary=related\r\n\r\n",
        "--related\r\nContent-Type: text/html\r\n\r\n<p>Body<img src=\"CID:%3clogo%3e\"><img src='cid:logo2'></p>\r\n",
        "--related\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\n",
        "Content-Disposition: inline; filename=logo.png\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a9ioAAAAASUVORK5CYII=\r\n",
        "--related\r\nContent-Type: image/png\r\nContent-ID: <logo2>\r\n",
        "Content-Disposition: inline; filename=another.png\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        "AAE=\r\n",
        "--related--\r\n--outer\r\nContent-Type: application/octet-stream\r\n",
        "Content-Disposition: attachment; filename=report.bin\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        "AAH/\r\n--outer--\r\n",
    );
    format!(
        "<t:MimeContent>\n{}\n</t:MimeContent>",
        STANDARD.encode(raw)
    )
}

fn get_item_fixture(xml: &str) -> String {
    let id = if xml.contains("item-moved") {
        "item-moved"
    } else if xml.contains("item-copied") {
        "item-copied"
    } else if xml.contains("draft-0") {
        "draft-0"
    } else if xml.contains("item-unavailable") {
        "item-unavailable"
    } else {
        assert!(xml.contains("item-original"));
        "item-original"
    };
    let mime = if id != "item-unavailable"
        && xml.contains("<t:IncludeMimeContent>true</t:IncludeMimeContent>")
    {
        attachment_mime_fixture()
    } else {
        String::new()
    };
    format!(
        r#"<m:Items><t:Message><t:ItemId Id="{id}" ChangeKey="refreshed-key"/>{mime}<t:ParentFolderId Id="folder-projects"/><t:Body BodyType="HTML">&lt;p&gt;Exchange loopback body&lt;/p&gt;</t:Body><t:ToRecipients><t:Mailbox><t:EmailAddress>exchange-fixture@example.test</t:EmailAddress></t:Mailbox></t:ToRecipients></t:Message></m:Items>"#
    )
}

async fn exchange_fixture(State(calls): State<Calls>, headers: HeaderMap, xml: String) -> Response {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let expected = STANDARD.encode(format!("{EMAIL}:{PASSWORD}"));
    if headers["authorization"]
        .to_str()
        .unwrap()
        .starts_with("NTLM ")
    {
        assert!(xml.is_empty());
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Basic realm=\"fixture\"")],
        )
            .into_response();
    }
    assert_eq!(headers["authorization"], format!("Basic {expected}"));
    let (op, payload) = if xml.contains("<m:FindFolder") {
        ("FindFolder", r#"<m:RootFolder IncludesLastItemInRange="true" TotalItemsInView="2"><t:Folders><t:Folder><t:FolderId Id="folder-inbox"/><t:DisplayName>Inbox</t:DisplayName><t:FolderClass>IPF.Note</t:FolderClass></t:Folder><t:Folder><t:FolderId Id="folder-projects"/><t:DisplayName>Projects</t:DisplayName><t:FolderClass>IPF.Note</t:FolderClass></t:Folder></t:Folders></m:RootFolder>"#.to_owned())
    } else if xml.contains("<m:GetFolder") {
        assert!(xml.contains("deleteditems") || xml.contains("inbox"));
        let (id, name) = if xml.contains("deleteditems") {
            ("folder-deleted", "Deleted Items")
        } else {
            ("folder-inbox", "Inbox")
        };
        (
            "GetFolder",
            format!(
                r#"<m:Folders><t:Folder><t:FolderId Id="{id}"/><t:DisplayName>{name}</t:DisplayName></t:Folder></m:Folders>"#
            ),
        )
    } else if xml.contains("<m:SyncFolderItems") {
        let inbox = xml.contains("folder-inbox") || xml.contains("Id=\"inbox\"");
        let (cursor, change) = if xml.contains("<m:SyncState>baseline</m:SyncState>") && inbox {
            ("second", r#"<t:ReadFlagChange><t:ItemId Id="item-original"/><t:IsRead>true</t:IsRead></t:ReadFlagChange>"#.to_owned())
        } else if inbox {
            ("baseline", format!("<t:Create>{MESSAGE}</t:Create>"))
        } else {
            ("projects-baseline", String::new())
        };
        (
            "SyncFolderItems",
            format!(
                "<m:SyncState>{cursor}</m:SyncState><m:IncludesLastItemInRange>true</m:IncludesLastItemInRange><m:Changes>{change}</m:Changes>"
            ),
        )
    } else if xml.contains("<m:GetItem") {
        ("GetItem", get_item_fixture(&xml))
    } else if xml.contains("<m:UpdateItem") {
        assert!(xml.contains("item-original"));
        assert!(xml.contains("message:IsRead"));
        ("UpdateItem", String::new())
    } else if xml.contains("<m:MoveItem") {
        assert!(xml.contains("item-original") && xml.contains("folder-projects"));
        assert!(xml.contains("refreshed-key"));
        ("MoveItem", r#"<m:Items><t:Message><t:ItemId Id="item-moved" ChangeKey="moved-key"/></t:Message></m:Items>"#.to_owned())
    } else if xml.contains("<m:CopyItem") {
        assert!(
            xml.contains("item-moved")
                && xml.contains("refreshed-key")
                && xml.contains("Id=\"deleteditems\"")
        );
        ("CopyItem", r#"<m:Items><t:Message><t:ItemId Id="item-copied" ChangeKey="copy-key"/></t:Message></m:Items>"#.to_owned())
    } else if xml.contains("<m:CreateItem") {
        assert!(xml.contains("SaveOnly") && xml.contains("Id=\"drafts\""));
        let prior = calls
            .lock()
            .unwrap()
            .iter()
            .filter(|op| **op == "CreateItem")
            .count();
        (
            "CreateItem",
            format!(
                r#"<m:Items><t:Message><t:ItemId Id="draft-{prior}" ChangeKey="draft-change-key"/></t:Message></m:Items>"#
            ),
        )
    } else if xml.contains("<m:DeleteItem") {
        assert!(xml.contains("item-copied") || xml.contains("draft-0"));
        ("DeleteItem", String::new())
    } else {
        panic!("unexpected Exchange fixture operation: {xml}");
    };
    calls.lock().unwrap().push(op);
    (
        [(header::CONTENT_TYPE, "text/xml; charset=utf-8")],
        soap(op, &payload),
    )
        .into_response()
}

fn configure_account(paths: &AppPaths, addr: SocketAddr) -> (MailboxStore, Account) {
    let config = AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        notifications: Some(mailbox_core::NotificationSettings {
            system_enabled: false,
            sound_enabled: false,
        }),
        ..AppConfig::default()
    };
    config.save_to_paths(paths).unwrap();
    let store = MailboxStore::open_app_database(paths).unwrap();
    let owner = account(&store, EMAIL, ProtocolKind::Exchange);
    let local = MailServerPreset {
        host: format!("http://{addr}"),
        port: addr.port(),
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual_override".to_owned(),
            domain: "example.test".to_owned(),
            incoming: local.clone(),
            outgoing: local,
            auth_hint: "password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            PASSWORD,
        )
        .unwrap();
    (store, owner)
}

async fn copy_and_delete(store: &MailboxStore, source: Uuid, trash: Uuid) {
    let copy = tokio::task::spawn_blocking(move || {
        mail::message_copy(request(json!({
            "message_id": source, "target_folder_id": trash
        })))
    })
    .await
    .unwrap()
    .unwrap();
    let copy_id = Uuid::parse_str(&copy.message_id).unwrap();
    assert!(copy.queued_sync_operation_id.is_some());
    assert!(store.ews_item_id(copy_id).unwrap().is_none());
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(
        store.ews_item_id(copy_id).unwrap().as_deref(),
        Some("item-copied")
    );
    assert_eq!(
        store.ews_item_id(source).unwrap().as_deref(),
        Some("item-moved")
    );
    let deleted = tokio::task::spawn_blocking(move || {
        mail::message_batch(request(json!({
            "message_ids": [copy_id], "action": {"kind": "delete"}
        })))
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(deleted.success_count, 1);
    assert_eq!(deleted.queued_sync_operation_ids.len(), 1);
    assert!(store.message_envelope(copy_id).is_err());
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(store.message_envelope(source).is_ok());
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

async fn assert_revalidate(store: &MailboxStore, owner: Uuid, calls: &Calls) {
    store
        .update_account_status(owner, AccountStatus::NeedsAuth)
        .unwrap();
    let credential = CredentialTarget::new(owner, CredentialKind::ImapPassword);
    AppSecretStore.delete_secret(&credential).unwrap();
    let revalidate = || sync_commands::account_revalidate(request(json!({"account_id": owner})));
    let missing = revalidate().await.unwrap();
    assert_eq!(missing.status, "needs_auth");
    assert!(!missing.imap_ok);
    assert!(calls.lock().unwrap().ends_with(&["DeleteItem"]));
    AppSecretStore.set_secret(&credential, PASSWORD).unwrap();
    let restored = revalidate().await.unwrap();
    assert_eq!(restored.status, "active");
    assert!(restored.imap_ok);
    assert!(calls.lock().unwrap().ends_with(&["FindFolder"]));
    assert_eq!(
        store.account_by_id(owner).unwrap().unwrap().status,
        AccountStatus::Active
    );
}

#[tokio::test]
async fn exchange_delta_body_and_writeback_use_current_item_identity() {
    let Some(paths) =
        isolated_profile("exchange::exchange_delta_body_and_writeback_use_current_item_identity")
    else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    mailbox_service::start_services(AppHost::headless(), true);
    let first = sync_commands::account_sync_now(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(first.total_inserted, 1, "{:?}", first.folders);
    let folders = store.list_folders(owner.id).unwrap();
    let inbox = folders
        .iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Inbox))
        .unwrap();
    let projects = folders
        .iter()
        .find(|folder| folder.name == "Projects")
        .unwrap();
    let messages = store
        .list_message_envelopes_by_folder(inbox.id, 10, 0)
        .unwrap();
    let item = &messages[0];
    assert_eq!(item.subject, "Fixture Exchange mail");
    assert!(!item.seen);
    assert_eq!(
        store.ews_item_id(item.id).unwrap().as_deref(),
        Some("item-original")
    );

    let body = || sync_commands::message_get_body(request(json!({"message_id": item.id})));
    let cold = body().await.unwrap();
    assert!(cold.downloaded);
    assert!(cold.text.contains("Exchange loopback body"));
    let warm = body().await.unwrap();
    assert!(!warm.downloaded);
    assert_eq!(warm.text, cold.text);
    let delta = sync_commands::account_sync_now(request(json!({
        "account_id": owner.id, "folder_id": inbox.id
    })))
    .await
    .unwrap();
    assert_eq!(delta.total_inserted, 0);
    assert!(store.message_envelope(item.id).unwrap().seen);
    let change = mail::message_update_flags(request(json!({
        "message_id": item.id, "seen": false
    })))
    .await
    .unwrap();
    assert!(change.queued_sync_operation_id.is_some());
    outbox_worker::outbox_replay_now().await.unwrap();
    let id = item.id;
    let target = projects.id;
    let moved = tokio::task::spawn_blocking(move || {
        mail::message_move(request(json!({
            "message_id": id, "target_folder_id": target
        })))
    })
    .await
    .unwrap()
    .unwrap();
    assert!(moved.queued_sync_operation_id.is_some());
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(store.message_envelope(id).unwrap().folder_id, target);
    assert_eq!(
        store.ews_item_id(id).unwrap().as_deref(),
        Some("item-moved")
    );
    assert_eq!(body().await.unwrap().text, cold.text);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    {
        let calls = calls.lock().unwrap();
        assert_eq!(calls.iter().filter(|&&op| op == "FindFolder").count(), 1);
        assert!(calls.ends_with(&["UpdateItem", "GetItem", "MoveItem"]));
    }
    let trash = folders
        .iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Trash))
        .unwrap();
    copy_and_delete(&store, id, trash.id).await;
    assert!(
        calls
            .lock()
            .unwrap()
            .ends_with(&["CopyItem", "GetItem", "DeleteItem"])
    );
    assert_revalidate(&store, owner.id, &calls).await;
    mailbox_service::shutdown_services();
    server.abort();
}

#[tokio::test]
async fn historical_exchange_move_reconciliation_never_reissues_the_move() {
    let Some(paths) = isolated_profile(
        "exchange::historical_exchange_move_reconciliation_never_reissues_the_move",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    mailbox_service::start_services(AppHost::headless(), true);
    let sync = sync_commands::account_sync_now(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(sync.total_inserted, 1);
    let folders = store.list_folders(owner.id).unwrap();
    let inbox = folders
        .iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Inbox))
        .unwrap();
    let projects = folders
        .iter()
        .find(|folder| folder.name == "Projects")
        .unwrap();
    let trash = folders
        .iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Trash))
        .unwrap();
    let confirmed = store
        .list_message_envelopes_by_folder(inbox.id, 10, 0)
        .unwrap()[0]
        .id;
    let unconfirmed = message(&store, inbox, "Independent Exchange fixture", 100);
    store.set_ews_item_id(unconfirmed, "item-copied").unwrap();
    let queue = |id, target| async move {
        let moved = tokio::task::spawn_blocking(move || {
            mail::message_move(request(json!({
                "message_id": id, "target_folder_id": target,
            })))
        })
        .await
        .unwrap()
        .unwrap();
        Uuid::parse_str(&moved.queued_sync_operation_id.unwrap()).unwrap()
    };
    let expected = queue(confirmed, projects.id).await;
    let mismatch = queue(unconfirmed, trash.id).await;
    for id in [expected, mismatch] {
        store
            .require_outbox_operation_remote_verification(id, r#"{"code":"FIXTURE_UNKNOWN"}"#)
            .unwrap();
    }

    calls.lock().unwrap().clear();
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(calls.lock().unwrap().as_slice(), ["GetItem"]);
    assert_eq!(
        store
            .list_outbox_operations_requiring_verification(10)
            .unwrap()[0]
            .id,
        mismatch
    );
    outbox_worker::outbox_replay_now().await.unwrap();
    let reads = calls.lock().unwrap().clone();
    assert_eq!(reads.iter().filter(|&&call| call == "GetItem").count(), 2);
    assert!(
        reads
            .iter()
            .all(|&call| matches!(call, "GetItem" | "GetFolder"))
    );
    let waiting = store
        .list_outbox_operations_requiring_verification(10)
        .unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, mismatch);
    assert_eq!(
        waiting[0].last_error_json.as_deref(),
        Some(r#"{"code":"EWS_MOVE_PARENT_MISMATCH"}"#)
    );
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(*calls.lock().unwrap(), reads);
    assert_eq!(
        store.ews_item_id(confirmed).unwrap().as_deref(),
        Some("item-original")
    );
    assert_eq!(
        store.message_envelope(confirmed).unwrap().folder_id,
        projects.id
    );
    mailbox_service::shutdown_services();
    server.abort();
}

#[tokio::test]
async fn sync_diagnostic_receipt_reports_loopback_read_and_no_remote_writes() {
    let Some(paths) = isolated_profile_with_options(
        "exchange::sync_diagnostic_receipt_reports_loopback_read_and_no_remote_writes",
        &["--diagnostic-sync", "--diagnostic-existing-oauth-only"],
        None,
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(
        tokio::task::spawn_blocking(mailbox_service::run_cli_mode_if_requested)
            .await
            .unwrap(),
        Some(0)
    );
    let bytes = fs::read(paths.config_dir().join("diagnostic-sync.json")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["remoteWrites"], false);
    assert_eq!(report["oauthRefreshDisabled"], true);
    let results = report["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result["accountId"], owner.id.to_string());
    assert_eq!(result["protocol"], "Exchange");
    assert_eq!(result["status"], "completed");
    assert_eq!(result["inserted"], 1);
    assert_eq!(store.message_count().unwrap(), 1);
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .all(|op| matches!(*op, "FindFolder" | "SyncFolderItems"))
    );
    let receipt = String::from_utf8(bytes).unwrap();
    assert!(!receipt.contains(EMAIL));
    assert!(!receipt.contains("Fixture Exchange mail"));
    server.abort();
}

#[tokio::test]
async fn exchange_reader_diagnostic_leaves_cache_and_id_intact_on_repeat() {
    let Some(paths) = isolated_profile_with_path_args(
        "exchange::exchange_reader_diagnostic_leaves_cache_and_id_intact_on_repeat",
        |paths| {
            vec![
                "--diagnostic-reader".into(),
                "--diagnostic-exchange-reader".into(),
                "--diagnostic-existing-oauth-only".into(),
                "--message=002f6e49-d057-40cc-8d72-3bbd535b05ee".into(),
                format!("--diagnostic-config-dir={}", paths.config_dir().display()).into(),
            ]
        },
        None,
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    AppConfig::update_at_paths(&paths, |config| {
        config.llm.enabled = false;
        config.deid.enabled = false;
        config.jev.enabled = false;
        config.ai_triage.auto_download_enabled = false;
        config.ai_triage.auto_summary_enabled = false;
        config.temp_mail.auto_grant_send = false;
        config
            .account_policies
            .insert(owner.email.clone(), request(json!({"read_only": true})));
    })
    .unwrap();
    let inbox = folder(&store, &owner, "inbox", Some(SpecialUse::Inbox), None);
    let id = Uuid::parse_str("002f6e49-d057-40cc-8d72-3bbd535b05ee").unwrap();
    let envelope = mailbox_core::MessageEnvelope {
        id,
        account_id: owner.id,
        folder_id: inbox.id,
        from: mailbox_core::EmailAddress {
            display_name: None,
            address: "sender@example.test".into(),
        },
        subject: "Diagnostic privacy fixture".into(),
        snippet: String::new(),
        seen: true,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(100),
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store.insert_message_envelope(&envelope).unwrap();
    store.set_ews_item_id(id, "item-original").unwrap();
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let run = || tokio::task::spawn_blocking(mailbox_service::run_cli_mode_if_requested);
    assert_eq!(run().await.unwrap(), Some(0));
    let receipt = paths.config_dir().join("diagnostic-reader.json");
    let saved = fs::read_to_string(&receipt).unwrap();
    let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(report["passed"], true);
    assert_eq!(report["result_kind"], "exchange");
    assert_eq!(report["item_id_preserved"], true);
    assert!(!saved.contains(&id.to_string()));
    assert!(!saved.contains("Exchange loopback body") && !saved.contains("sender@example.test"));
    assert_eq!(run().await.unwrap(), Some(1));
    assert_eq!(fs::read_to_string(&receipt).unwrap(), saved);
    fs::remove_file(&receipt).unwrap();
    assert_eq!(run().await.unwrap(), Some(1));
    assert!(!receipt.exists());
    assert_eq!(calls.lock().unwrap().as_slice(), ["GetItem"]);
    assert!(store.message_envelope(id).unwrap().seen);
    assert_eq!(
        store.ews_item_id(id).unwrap().as_deref(),
        Some("item-original")
    );
    server.abort();
}

#[tokio::test]
async fn exchange_reader_repairs_cached_body_and_saves_attachments() {
    use sync_commands::attachment::{
        AttachmentRequest, message_attachment_bytes, message_attachment_save,
    };
    let Some(paths) =
        isolated_profile("exchange::exchange_reader_repairs_cached_body_and_saves_attachments")
    else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let inbox = folder(&store, &owner, "inbox", Some(SpecialUse::Inbox), None);
    let id = message(&store, &inbox, "Exchange attachment fixture", 100);
    store.set_ews_item_id(id, "item-original").unwrap();
    let blobs = mailbox_storage::BlobStore::open_app_blobs(&paths).unwrap();
    let old = blobs
        .put_message_body(
            id,
            b"Content-Type: text/html; charset=utf-8\r\n\r\n<p>Body<img src=\"cid:logo\"></p>",
        )
        .unwrap();
    store.set_message_body_ref(id, &old).unwrap();
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let read = || {
        sync_commands::message_get_body(sync_commands::MessageBodyRequestDto {
            message_id: id.to_string(),
            request_id: None,
        })
    };
    let first = read().await.unwrap();
    assert_eq!(first.attachments.len(), 3);
    assert!(
        first
            .html
            .as_ref()
            .unwrap()
            .contains("src=\"data:image/png;base64,")
    );
    assert!(
        first
            .html
            .as_ref()
            .unwrap()
            .contains("src='data:image/png;base64,AAE='")
    );
    let cached = read().await.unwrap();
    assert!(!cached.downloaded);
    assert_eq!(cached.html, first.html);
    assert_eq!(calls.lock().unwrap().as_slice(), ["GetItem"]);
    assert_eq!(
        store.ews_item_id(id).unwrap().as_deref(),
        Some("item-original")
    );

    let request = |name: &str| {
        let part = cached
            .attachments
            .iter()
            .find(|part| part.filename == name)
            .unwrap();
        AttachmentRequest {
            message_id: id.to_string(),
            filename: part.filename.clone(),
            attachment_index: Some(part.attachment_index),
            remote_attachment_id: None,
            request_id: None,
        }
    };
    let image = message_attachment_bytes(request("logo.png")).await.unwrap();
    assert!(image.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let saved = message_attachment_save(request("logo.png")).await.unwrap();
    assert_eq!(fs::read(saved.path).unwrap(), image.bytes);
    let saved = message_attachment_save(request("report.bin"))
        .await
        .unwrap();
    assert_eq!(fs::read(saved.path).unwrap(), [0, 1, 255]);
    server.abort();
}

#[tokio::test]
async fn exchange_failed_mime_repair_keeps_legacy_body_and_rejects_stale_publication() {
    let Some(paths) = isolated_profile(
        "exchange::exchange_failed_mime_repair_keeps_legacy_body_and_rejects_stale_publication",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let inbox = folder(&store, &owner, "inbox", Some(SpecialUse::Inbox), None);
    let id = message(&store, &inbox, "Exchange unavailable MIME fixture", 100);
    store.set_ews_item_id(id, "item-unavailable").unwrap();
    store.update_message_has_attachment(id, true).unwrap();
    let blobs = mailbox_storage::BlobStore::open_app_blobs(&paths).unwrap();
    let old = blobs
        .put_message_body(id, b"Content-Type: text/plain\r\n\r\nOld cached body")
        .unwrap();
    store.set_message_body_ref(id, &old).unwrap();
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let response = sync_commands::message_get_body(sync_commands::MessageBodyRequestDto {
        message_id: id.to_string(),
        request_id: None,
    })
    .await
    .unwrap();
    assert_eq!(response.text.trim(), "Old cached body");
    assert!(!response.downloaded);
    assert!(response.attachments.is_empty());
    assert_eq!(calls.lock().unwrap().as_slice(), ["GetItem"]);
    assert!(
        !store
            .publish_ews_body(
                id,
                "item-unavailable",
                Some("stale-ref"),
                "replacement",
                true
            )
            .unwrap()
    );
    assert!(
        !store
            .publish_ews_body(id, "stale-item", Some(&old), "replacement", true)
            .unwrap()
    );
    assert_eq!(
        store.complete_body_state(id).unwrap().reference.as_deref(),
        Some(old.as_str())
    );
    server.abort();
}

#[tokio::test]
async fn exchange_draft_writeback_replaces_the_previous_remote_snapshot() {
    let Some(paths) = isolated_profile(
        "exchange::exchange_draft_writeback_replaces_the_previous_remote_snapshot",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let drafts = folder(&store, &owner, "drafts", Some(SpecialUse::Drafts), None);
    mailbox_service::account::identity_upsert(request(json!({
        "account_id": owner.id, "display_name": "Exchange draft fixture", "email": owner.email,
        "is_default": true,
    })))
    .unwrap();
    let calls = Calls::default();
    let app = Router::new()
        .route("/EWS/Exchange.asmx", post(exchange_fixture))
        .with_state(Arc::clone(&calls));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let save = |id: Option<Uuid>, body: &str| {
        mail::compose_save_draft(request(json!({
            "account_id": owner.id, "draft_message_id": id, "subject": "Fixture draft",
            "to": [{"address": EMAIL}], "text_body": body,
        })))
        .unwrap()
    };
    let initial = save(None, "Initial draft body");
    let id = Uuid::parse_str(&initial.draft_message_id).unwrap();
    assert_eq!(store.message_envelope(id).unwrap().folder_id, drafts.id);
    assert_eq!(store.list_pending_outbox_operations(10).unwrap().len(), 1);
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(calls.lock().unwrap().as_slice(), ["CreateItem"]);
    let second = save(Some(id), "Updated draft body");
    assert_eq!(second.draft_message_id, initial.draft_message_id);
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        ["CreateItem", "CreateItem", "GetItem", "DeleteItem"]
    );
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    let resumed = mail::compose_resume_draft(owner.id, id, Some(false))
        .await
        .unwrap();
    assert_eq!(resumed.draft.body, "Updated draft body");
    assert_eq!(
        store
            .list_message_envelopes_by_folder(drafts.id, 10, 0)
            .unwrap()
            .len(),
        1
    );
    server.abort();
}
