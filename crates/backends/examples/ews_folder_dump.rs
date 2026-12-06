//! Dump mail folders as TSV: `special_use` \t name \t `folder_id` \t `parent_folder_id`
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
    let folders = client.find_folders(&auth).await.expect("find");
    for f in folders {
        let su = f.special_use.unwrap_or_default();
        let id = f.folder_id.unwrap_or_default();
        let parent = f.parent_folder_id.unwrap_or_default();
        println!(
            "{su}\t{}\t{id}\t{parent}",
            f.display_name.replace('\t', " ")
        );
    }
}
