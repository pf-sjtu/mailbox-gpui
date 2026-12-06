use super::{account, folder, isolated_profile, request};
use mailbox_core::{
    AccountServerConfig, AccountStatus, AppConfig, CredentialKind, CredentialTarget,
    MailServerPreset, ProtocolKind, SecretStore, SocketSecurity, SpecialUse, SyncPreferences,
};
use mailbox_service::{
    platform::{AppEvent, AppHost},
    runtime::{self, RunSnapshot},
};
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::json;
use std::time::Duration;

async fn completion(
    events: &mut tokio::sync::broadcast::Receiver<AppEvent>,
    run_id: &str,
) -> RunSnapshot {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let AppEvent::SyncCompleted(snapshot) = events.recv().await.unwrap()
                && snapshot.run_id == run_id
            {
                return snapshot;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn manual_sync_deduplicates_and_cancels_a_stalled_loopback_connection() {
    let Some(paths) = isolated_profile(
        "scheduler::manual_sync_deduplicates_and_cancels_a_stalled_loopback_connection",
    ) else {
        return;
    };
    let config = AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        ..AppConfig::default()
    };
    config.save_to_paths(&paths).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let preset = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: listener.local_addr().unwrap().port(),
        security: SocketSecurity::Ssl,
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "scheduler@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual_override".to_owned(),
            domain: "example.test".to_owned(),
            incoming: preset.clone(),
            outgoing: preset,
            auth_hint: "app_password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            "fixture-password",
        )
        .unwrap();
    let host = AppHost::headless();
    let mut events = host.subscribe();
    mailbox_service::start_services(host, true);
    let submit = || {
        runtime::runtime_sync_submit(request(json!({
            "account_id": owner.id, "folder_id": inbox.id, "lookback_days": 7
        })))
        .unwrap()
    };
    let first = submit();
    assert_eq!(first.status, "queued");
    // 保持真实 TCP 连接打开，等待取消打断尚未完成的 TLS 握手。
    let (_stalled, peer) = tokio::time::timeout(Duration::from_secs(8), listener.accept())
        .await
        .unwrap()
        .unwrap();
    assert!(peer.ip().is_loopback());
    assert_eq!(submit().run_id, first.run_id);
    let live = runtime::runtime_snapshot().unwrap();
    assert_eq!(live.runs.len(), 1);
    assert_eq!(live.active_connections, 1);
    runtime::runtime_cancel(request(json!({"runId": first.run_id}))).unwrap();
    let cancelled = completion(&mut events, &first.run_id).await;
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.error_code.as_deref(), Some("RUNTIME_CANCELLED"));
    assert!(cancelled.finished_at_epoch_secs.is_some());
    assert_eq!(
        store.account_by_id(owner.id).unwrap().unwrap().status,
        AccountStatus::Active
    );
    assert_eq!(store.message_count().unwrap(), 0);
    let final_state = runtime::runtime_snapshot().unwrap();
    assert_eq!(final_state.active_connections, 0);
    assert_eq!(final_state.queue_depth, 0);
    mailbox_service::shutdown_services();
}
