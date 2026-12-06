//! Live Outlook XOAUTH2 with retries
use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{
    CredentialKind, CredentialTarget, NativeCredentialStore, OAuthProvider, SecretStore,
    SocketSecurity, THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID, refresh_oauth_token,
};
use std::time::Duration;
use uuid::Uuid;

#[tokio::main]
async fn main() {
    let account_id = Uuid::parse_str(
        &std::env::var("MAILBOX_LIVE_ACCOUNT_ID").expect("请设置 MAILBOX_LIVE_ACCOUNT_ID"),
    )
    .expect("MAILBOX_LIVE_ACCOUNT_ID 必须是 UUID");
    let email = std::env::var("MAILBOX_LIVE_EMAIL").expect("请设置 MAILBOX_LIVE_EMAIL");
    let secrets = NativeCredentialStore;
    let refresh = secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthRefresh,
        ))
        .unwrap()
        .expect("refresh");
    let tokens = refresh_oauth_token(
        OAuthProvider::Microsoft,
        THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
        &refresh,
        Duration::from_secs(30),
    )
    .await
    .expect("refresh token");
    let client = AsyncImapClient::new(ImapConnectionConfig {
        account_id,
        host: "outlook.office365.com".into(),
        port: 993,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(45),
    });
    match client.login_xoauth2(&email, &tokens.access_token).await {
        Ok(()) => println!("RUST_XOAUTH2_OK"),
        Err(e) => println!("RUST_XOAUTH2_ERR {e}"),
    }
}
