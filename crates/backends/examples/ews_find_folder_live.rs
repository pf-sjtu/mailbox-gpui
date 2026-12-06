//! Live Exchange EWS `FindFolder`.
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
        .expect("password");
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).expect("client");
    let auth = EwsAuth::Basic { username, password };
    match client.find_folders(&auth).await {
        Ok(folders) => {
            println!("FIND_FOLDER_OK count={}", folders.len());
            for f in folders.iter().take(30) {
                println!(
                    "  su={:?} class={:?} name={} path={}",
                    f.special_use,
                    f.folder_class,
                    f.display_name,
                    f.path.chars().take(40).collect::<String>()
                );
            }
            if folders.len() > 30 {
                println!("  ... +{} more", folders.len() - 30);
            }
        }
        Err(e) => println!("FIND_FOLDER_ERR {e}"),
    }
}
