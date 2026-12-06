//! Live Outlook SMTP XOAUTH2 probe using keyring `oauth_access`.
use mailbox_backends::{OutboundMessage, SmtpClient, SmtpConnectionConfig};
use mailbox_core::{
    CredentialKind, CredentialTarget, EmailAddress, NativeCredentialStore, SecretStore,
    SocketSecurity,
};
use std::time::Duration;
use uuid::Uuid;

fn main() {
    let account_id = Uuid::parse_str(
        &std::env::var("MAILBOX_LIVE_ACCOUNT_ID").expect("请设置 MAILBOX_LIVE_ACCOUNT_ID"),
    )
    .expect("MAILBOX_LIVE_ACCOUNT_ID 必须是 UUID");
    let email = std::env::var("MAILBOX_LIVE_EMAIL").expect("请设置 MAILBOX_LIVE_EMAIL");
    let token = NativeCredentialStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthAccess,
        ))
        .expect("keyring")
        .expect("oauth access present");
    let client = SmtpClient::new(SmtpConnectionConfig {
        host: "smtp.office365.com".into(),
        port: 587,
        security: SocketSecurity::Starttls,
        timeout: Duration::from_secs(45),
    });
    let draft = OutboundMessage {
        from: EmailAddress {
            display_name: None,
            address: email.clone(),
        },
        to: vec![EmailAddress {
            display_name: None,
            address: email.clone(),
        }],
        cc: vec![],
        bcc: vec![],
        subject: "mailbox xoauth2 smtp probe".into(),
        text_body: "probe".into(),
        html_body: None,
        attachments: vec![],
        request_read_receipt: false,
        extra_headers: vec![],
    };
    match client.send_message_xoauth2(&email, &token, &draft) {
        Ok(id) => println!("SMTP_XOAUTH2_OK message_id={id}"),
        Err(e) => println!("SMTP_XOAUTH2_ERR {e}"),
    }
}
