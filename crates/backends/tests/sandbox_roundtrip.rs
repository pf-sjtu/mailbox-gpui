//! 真实协议沙箱发收往返测试，驱动本项目自己的 `SmtpClient` 与 `AsyncImapClient`
//! 对接活的 `GreenMail`（或 `Stalwart`）实例，验证非 mock 的 SMTP 投递 + IMAP 拉取闭环。
//!
//! 默认 `#[ignore]`。`GreenMail` 使用自签证书，需启用 `insecure-tls-sandbox` feature
//! 让 TLS 接受自签证书（该 feature 默认关闭，绝不进入生产构建）：
//! ```text
//! java -Dgreenmail.setup.test.all -Dgreenmail.users=test@example.test:test-password \
//!   -jar greenmail-standalone-2.1.8.jar
//! cargo test -p mailbox-backends --features insecure-tls-sandbox \
//!   --test sandbox_roundtrip -- --ignored --nocapture
//! ```
//! 可选环境变量覆盖默认：`MAILBOX_SANDBOX_HOST`、`MAILBOX_SANDBOX_IMAPS_PORT`(3993)、
//! `MAILBOX_SANDBOX_SMTPS_PORT`(3465)、`MAILBOX_SANDBOX_USERNAME`、`MAILBOX_SANDBOX_PASSWORD`。

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox（GreenMail 自签证书）"]
async fn smtp_send_then_imap_fetch_roundtrip() {
    #[cfg(not(feature = "insecure-tls-sandbox"))]
    {
        eprintln!("跳过：GreenMail 自签证书需启用 `--features insecure-tls-sandbox` 才能建立 TLS");
    }

    #[cfg(feature = "insecure-tls-sandbox")]
    {
        use mailbox_backends::{
            OutboundMessage,
            imap::{AsyncImapClient, ImapConnectionConfig},
            smtp::{SmtpAuth, SmtpClient, SmtpConnectionConfig},
        };
        use mailbox_core::{EmailAddress, SocketSecurity};
        use std::time::Duration;
        use uuid::Uuid;

        fn env_or(key: &str, default: &str) -> String {
            std::env::var(key)
                .ok()
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| default.to_owned())
        }
        fn env_u16(key: &str, default: u16) -> u16 {
            std::env::var(key)
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(default)
        }
        fn addr(address: &str) -> EmailAddress {
            EmailAddress {
                display_name: None,
                address: address.to_owned(),
            }
        }

        let host = env_or("MAILBOX_SANDBOX_HOST", "127.0.0.1");
        let imaps_port = env_u16("MAILBOX_SANDBOX_IMAPS_PORT", 3993);
        let smtps_port = env_u16("MAILBOX_SANDBOX_SMTPS_PORT", 3465);
        let username = env_or("MAILBOX_SANDBOX_USERNAME", "test@example.test");
        let password = env_or("MAILBOX_SANDBOX_PASSWORD", "test-password");
        let timeout = Duration::from_secs(10);

        // 唯一主题，便于在 INBOX 中精确定位本次投递。
        let subject = format!("sandbox-roundtrip-{}", Uuid::new_v4());
        let draft = OutboundMessage {
            from: addr(&username),
            to: vec![addr(&username)],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            text_body: "真实协议沙箱往返测试正文".to_owned(),
            html_body: None,
            attachments: Vec::new(),
            request_read_receipt: false,
            extra_headers: Vec::new(),
        };

        // 1) 用真实 SmtpClient 经 SMTPS 投递（self-send）。
        let smtp = SmtpClient::new(SmtpConnectionConfig {
            host: host.clone(),
            port: smtps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });
        let auth = SmtpAuth {
            username: &username,
            secret: &password,
        };
        let message_id = smtp.send_message(&auth, &draft).expect("SMTP 发送应成功");
        eprintln!("已发送 message-id={message_id} subject={subject}");

        // 2) 用真实 AsyncImapClient 经 IMAPS 登录并 LIST，应包含 INBOX。
        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: host.clone(),
            port: imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });
        let folders = imap
            .list_folders(&username, &password)
            .await
            .expect("IMAP LIST 应成功");
        assert!(
            folders
                .iter()
                .any(|folder| folder.path.eq_ignore_ascii_case("INBOX")),
            "LIST 应包含 INBOX，实际={:?}",
            folders.iter().map(|f| &f.path).collect::<Vec<_>>()
        );

        // 3) 轮询 INBOX 直到出现本次投递的主题（投递为异步，给若干次重试）。
        let mut found = false;
        for attempt in 0..15 {
            // page 为 0 索引：第一页。
            let envelopes = imap
                .fetch_envelopes(&username, &password, "INBOX", 0, 50)
                .await
                .expect("IMAP FETCH 应成功");
            if envelopes
                .iter()
                .any(|envelope| envelope.subject.as_deref() == Some(subject.as_str()))
            {
                found = true;
                eprintln!("第 {attempt} 次命中主题");
                break;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        assert!(found, "应在 INBOX 中收到主题 {subject}");
    }
}
