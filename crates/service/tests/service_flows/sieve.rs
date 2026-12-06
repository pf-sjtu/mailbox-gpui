use super::{account, isolated_profile, request};
use mailbox_core::{AccountServerConfig, MailServerPreset, ProtocolKind, SocketSecurity};
use mailbox_service::{dtos::SieveDeployRequestDto, rules};
use mailbox_storage::MailboxStore;
use serde_json::json;

#[tokio::test]
async fn sieve_deploy_rejects_stale_script_and_loads_only_account_endpoint() {
    let Some(paths) = isolated_profile(
        "sieve::sieve_deploy_rejects_stale_script_and_loads_only_account_endpoint",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "sieve-deploy@example.test", ProtocolKind::ImapSmtp);
    let pop = account(&store, "sieve-pop@example.test", ProtocolKind::Pop3Smtp);
    let local = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: 993,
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
            incoming_username: Some("local-login".to_owned()),
            outgoing_username: None,
        })
        .unwrap();
    let deploy = || {
        request::<SieveDeployRequestDto>(json!({
            "account_id": owner.id, "sieve_host": "127.0.0.1",
            "sieve_port": 4190, "username": "local-login"
        }))
    };
    let mut wrong_host = deploy();
    wrong_host.sieve_host = "127.0.0.2".to_owned();
    assert!(
        rules::sieve_deploy(wrong_host)
            .await
            .unwrap_err()
            .contains("主机")
    );
    let mut wrong_port = deploy();
    wrong_port.sieve_port = Some(14190);
    assert!(
        rules::sieve_deploy(wrong_port)
            .await
            .unwrap_err()
            .contains("端口")
    );
    let mut wrong_user = deploy();
    wrong_user.username = "other-login".to_owned();
    assert!(
        rules::sieve_deploy(wrong_user)
            .await
            .unwrap_err()
            .contains("用户名")
    );
    let mut wrong_protocol = deploy();
    wrong_protocol.account_id = pop.id.to_string();
    assert!(
        rules::sieve_deploy(wrong_protocol)
            .await
            .unwrap_err()
            .contains("IMAP/SMTP")
    );
    assert!(
        rules::sieve_deploy(deploy())
            .await
            .unwrap_err()
            .contains("没有可部署")
    );

    rules::mail_rule_upsert(request(json!({
        "account_id": owner.id, "name": "Mark receipt", "priority": 5,
        "enabled": true, "match_kind": "all", "stop_after_match": true,
        "conditions": [{"field": "subject", "op": "contains", "value": "receipt"}],
        "actions": [{"kind": "mark_read"}]
    })))
    .unwrap();
    let mut stale = deploy();
    stale.snapshot = Some(request(json!({
        "active_script_name": "fixture", "proposed_script": "keep;"
    })));
    assert!(
        rules::sieve_deploy(stale)
            .await
            .unwrap_err()
            .contains("本地规则已变化")
    );
    assert!(
        rules::sieve_deploy(deploy())
            .await
            .unwrap_err()
            .contains("imap password not found")
    );
    assert!(
        rules::sieve_list_scripts(request(json!({"account_id": owner.id})))
            .await
            .unwrap_err()
            .contains("imap password not found")
    );
}
