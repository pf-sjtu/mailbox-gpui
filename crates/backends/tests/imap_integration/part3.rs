#[cfg(feature = "insecure-tls-sandbox")]
use super::*;

// ============================================================
// 测试5: 邮件搜索（通过主题过滤）
// ============================================================

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox"]
async fn message_search_by_subject() {
    #[cfg(feature = "insecure-tls-sandbox")]
    {
        use mailbox_backends::{
            OutboundMessage,
            imap::{AsyncImapClient, ImapConnectionConfig},
            smtp::{SmtpAuth, SmtpClient, SmtpConnectionConfig},
        };
        use mailbox_core::SocketSecurity;
        use std::time::Duration;
        use uuid::Uuid;

        use self::sandbox_helpers::{addr, load_config};

        let config = load_config();
        let timeout = Duration::from_secs(10);

        // 1) 发送带有唯一标记的邮件
        let unique_marker = format!("search-{}", Uuid::new_v4());
        let subject = format!("{unique_marker}-subject");
        let draft = OutboundMessage {
            from: addr(&config.username),
            to: vec![addr(&config.username)],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            text_body: "搜索测试邮件".to_owned(),
            html_body: None,
            attachments: Vec::new(),
            request_read_receipt: false,
            extra_headers: Vec::new(),
        };

        let smtp = SmtpClient::new(SmtpConnectionConfig {
            host: config.host.clone(),
            port: config.smtps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });
        smtp.send_message(
            &SmtpAuth {
                username: &config.username,
                secret: &config.password,
            },
            &draft,
        )
        .expect("SMTP发送应成功");

        // 2) 等待邮件到达
        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });

        let mut found = false;
        for _ in 0..15 {
            let envelopes = imap
                .fetch_envelopes(&config.username, &config.password, "INBOX", 0, 100)
                .await
                .expect("FETCH应成功");

            if envelopes
                .iter()
                .any(|e| e.subject.as_deref() == Some(&subject))
            {
                found = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        assert!(found, "应能找到测试邮件");

        // 3) 通过分页搜索验证
        let envelopes = imap
            .fetch_envelopes(&config.username, &config.password, "INBOX", 0, 100)
            .await
            .expect("FETCH应成功");

        let matching: Vec<_> = envelopes
            .iter()
            .filter(|e| {
                e.subject
                    .as_ref()
                    .map_or(false, |s| s.contains(&unique_marker))
            })
            .collect();

        assert_eq!(matching.len(), 1, "应恰好找到1封匹配邮件");
        assert_eq!(
            matching[0].subject.as_deref(),
            Some(subject.as_str()),
            "主题应匹配"
        );
    }
}
