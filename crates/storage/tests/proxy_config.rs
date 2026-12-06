//! 账户级代理配置测试。

use mailbox_core::{Account, AccountProxyConfig, AccountStatus, AuthType, ProtocolKind, ProxyKind};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn stores_proxy_config_without_secret_material() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let config = AccountProxyConfig {
        account_id: account.id,
        kind: ProxyKind::Socks5,
        host: "127.0.0.1".to_owned(),
        port: 1080,
        username: Some("proxy-user".to_owned()),
    };

    store
        .upsert_account_proxy_config(&config)
        .expect("proxy config inserts");

    let loaded = store
        .account_proxy_config(account.id)
        .expect("proxy config reads")
        .expect("proxy config exists");
    assert_eq!(loaded, config);
}

#[test]
fn upserts_and_clears_proxy_config() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let initial = AccountProxyConfig {
        account_id: account.id,
        kind: ProxyKind::Http,
        host: "proxy-a.example.com".to_owned(),
        port: 8080,
        username: None,
    };
    let updated = AccountProxyConfig {
        account_id: account.id,
        kind: ProxyKind::Socks5,
        host: "proxy-b.example.com".to_owned(),
        port: 1081,
        username: Some("user-b".to_owned()),
    };

    store
        .upsert_account_proxy_config(&initial)
        .expect("initial proxy config inserts");
    store
        .upsert_account_proxy_config(&updated)
        .expect("updated proxy config upserts");

    assert_eq!(
        store
            .account_proxy_config(account.id)
            .expect("proxy reads after update"),
        Some(updated)
    );

    store
        .delete_account_proxy_config(account.id)
        .expect("proxy clears");
    assert_eq!(
        store
            .account_proxy_config(account.id)
            .expect("proxy reads after clear"),
        None
    );
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}
