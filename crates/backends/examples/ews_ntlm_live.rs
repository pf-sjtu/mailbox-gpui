//! Live Exchange EWS `FindItem` via NTLM.
use mailbox_backends::{EwsAuth, EwsClient, EwsConnectionConfig};
use mailbox_core::{CredentialKind, CredentialTarget, NativeCredentialStore, SecretStore};
use uuid::Uuid;

#[tokio::main]
async fn main() {
    let account_id = Uuid::parse_str(
        &std::env::var("MAILBOX_LIVE_ACCOUNT_ID").expect("请设置 MAILBOX_LIVE_ACCOUNT_ID"),
    )
    .expect("MAILBOX_LIVE_ACCOUNT_ID 必须是 UUID");
    let endpoint = std::env::var("MAILBOX_EWS_URL").expect("请设置 MAILBOX_EWS_URL");
    let username = std::env::var("MAILBOX_EWS_USER").expect("请设置 MAILBOX_EWS_USER");
    let password = NativeCredentialStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ImapPassword,
        ))
        .expect("keyring")
        .expect("password present");
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).expect("client");
    let auth = EwsAuth::Basic { username, password };
    match client.find_items(&auth, "inbox", 5, 0).await {
        Ok(items) => {
            println!("OK count={}", items.len());
            for it in items.iter().take(5) {
                println!(
                    " - {} | {}",
                    it.date_received,
                    it.subject.chars().take(60).collect::<String>()
                );
            }
        }
        Err(e) => println!("ERR {e}"),
    }
}
