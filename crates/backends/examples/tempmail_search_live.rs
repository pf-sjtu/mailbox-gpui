//! Live: admin address search + total count.
use mailbox_backends::tempmail::TempMailClient;
use mailbox_core::{CredentialKind, CredentialTarget, NativeCredentialStore, SecretStore};
use uuid::Uuid;

#[tokio::main]
async fn main() {
    let base =
        std::env::var("MAILBOX_TEMP_EMAIL_BASE_URL").expect("请设置 MAILBOX_TEMP_EMAIL_BASE_URL");
    let search = std::env::var("MAILBOX_TEMPMAIL_SEARCH").expect("请设置 MAILBOX_TEMPMAIL_SEARCH");
    let admin = NativeCredentialStore
        .get_secret(&CredentialTarget::new(
            Uuid::nil(),
            CredentialKind::TempEmailAdminPassword,
        ))
        .expect("keyring")
        .expect("admin password");
    let client = TempMailClient::with_base_url(base).expect("client");

    for (label, query) in [("all", None), ("configured", Some(search.as_str()))] {
        let page = client
            .admin_addresses(&admin, 5, 0, query)
            .await
            .expect("admin_addresses");
        println!(
            "query={label:?} count={} page={}",
            page.count,
            page.results.len()
        );
        for a in page.results.iter().take(5) {
            println!(
                "  id={} mails={} {}",
                a.id,
                a.mail_count,
                a.address.chars().take(48).collect::<String>()
            );
        }
    }
}
