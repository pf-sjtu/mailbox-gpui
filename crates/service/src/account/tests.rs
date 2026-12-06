use super::*;

#[test]
fn exchange_endpoint_resolution_failure_keeps_needs_auth() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let account_id = Uuid::new_v4();
    let account = Account {
        id: account_id,
        email: "exchange.invalid.example".to_owned(),
        display_name: "Exchange".to_owned(),
        protocol: ProtocolKind::Exchange,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account");

    assert!(crate::ews_sync::resolve_ews_endpoint_and_user_pub(&store, &account).is_err());
    set_exchange_needs_auth(&store, account_id).expect("status");

    let stored = store.list_accounts().expect("accounts");
    assert_eq!(stored[0].status, AccountStatus::NeedsAuth);
}

#[test]
fn oauth_begin_auth_falls_back_to_thunderbird_client_for_google_and_microsoft() {
    let google = oauth_begin_auth(OAuthBeginRequestDto {
        provider: "google".to_owned(),
        client_id: None,
        redirect_port: 8765,
    })
    .expect("google oauth_begin_auth should succeed with built-in fallback");
    assert_eq!(google.provider, "google");
    assert!(!google.client_id.trim().is_empty());
    assert!(google.authorization_url.contains("client_id="));
    assert!(google.authorization_url.contains("access_type=offline"));

    let microsoft = oauth_begin_auth(OAuthBeginRequestDto {
        provider: "microsoft".to_owned(),
        client_id: None,
        redirect_port: 8765,
    })
    .expect("microsoft oauth_begin_auth should succeed with built-in fallback");
    assert_eq!(microsoft.provider, "microsoft");
    assert!(!microsoft.client_id.trim().is_empty());
    assert!(microsoft.authorization_url.contains("client_id="));
}
