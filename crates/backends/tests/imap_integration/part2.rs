#[cfg(feature = "insecure-tls-sandbox")]
use super::*;

// ============================================================
// 测试3: 邮件移动操作
// ============================================================

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox"]
#[allow(clippy::too_many_lines)] // 端到端沙箱流程,按步骤线性展开更可读。
async fn message_move_operation() {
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

        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });

        // 1) 创建目标文件夹
        let target_folder = format!("move-target-{}", Uuid::new_v4());
        imap.create_folder(
            &config.username,
            &config.password,
            &target_folder,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("创建目标文件夹应成功");

        // 2) 发送测试邮件
        let subject = format!("move-test-{}", Uuid::new_v4());
        let draft = OutboundMessage {
            from: addr(&config.username),
            to: vec![addr(&config.username)],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            text_body: "移动操作测试邮件".to_owned(),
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

        // 3) 等待邮件到达并获取UID
        let mut target_uid = None;
        for _ in 0..15 {
            let envelopes = imap
                .fetch_envelopes(&config.username, &config.password, "INBOX", 0, 50)
                .await
                .expect("FETCH应成功");
            if let Some(env) = envelopes
                .iter()
                .find(|e| e.subject.as_deref() == Some(&subject))
            {
                target_uid = Some(env.uid);
                break;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let uid = target_uid.expect("应能找到测试邮件");

        // 4) 移动邮件到目标文件夹
        imap.move_uid_message(
            &config.username,
            &config.password,
            "INBOX",
            uid,
            &target_folder,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("移动应成功");
        eprintln!("已移动邮件 UID={uid} 到 {target_folder}");

        // 5) 验证邮件已从INBOX移除
        let inbox_envelopes = imap
            .fetch_envelopes(&config.username, &config.password, "INBOX", 0, 50)
            .await
            .expect("INBOX FETCH应成功");
        assert!(
            !inbox_envelopes
                .iter()
                .any(|e| e.subject.as_deref() == Some(&subject)),
            "邮件应已从INBOX移除"
        );

        // 6) 验证邮件已到达目标文件夹
        let target_envelopes = imap
            .fetch_envelopes(&config.username, &config.password, &target_folder, 0, 50)
            .await
            .expect("目标文件夹FETCH应成功");
        assert!(
            target_envelopes
                .iter()
                .any(|e| e.subject.as_deref() == Some(&subject)),
            "邮件应在目标文件夹中"
        );

        // 7) 等待移动操作完全提交
        tokio::time::sleep(Duration::from_millis(500)).await;

        // 8) 清理：尝试删除测试文件夹（GreenMail可能有延迟，失败不阻塞测试）
        let imap_cleanup = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });
        match imap_cleanup
            .delete_folder(
                &config.username,
                &config.password,
                &target_folder,
                mailbox_core::ImapAuthKind::Password,
            )
            .await
        {
            Ok(()) => eprintln!("已删除文件夹: {target_folder}"),
            Err(e) => eprintln!("删除文件夹失败（可忽略）: {e}"),
        }
    }
}

// ============================================================
// 测试4: 多封邮件批量发送和接收
// ============================================================

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox"]
async fn batch_email_send_receive() {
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
        let batch_size = 5;

        // 1) 批量发送邮件
        let mut subjects = Vec::new();
        let smtp = SmtpClient::new(SmtpConnectionConfig {
            host: config.host.clone(),
            port: config.smtps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });

        for i in 0..batch_size {
            let subject = format!("batch-test-{}-{}", Uuid::new_v4(), i);
            let draft = OutboundMessage {
                from: addr(&config.username),
                to: vec![addr(&config.username)],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: subject.clone(),
                text_body: format!("批量测试邮件 #{i}"),
                html_body: None,
                attachments: Vec::new(),
                request_read_receipt: false,
                extra_headers: Vec::new(),
            };

            smtp.send_message(
                &SmtpAuth {
                    username: &config.username,
                    secret: &config.password,
                },
                &draft,
            )
            .expect("SMTP发送应成功");
            subjects.push(subject);
        }
        eprintln!("已发送 {batch_size} 封邮件");

        // 2) 等待所有邮件到达
        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });

        let mut found_count = 0;
        for _ in 0..30 {
            let envelopes = imap
                .fetch_envelopes(&config.username, &config.password, "INBOX", 0, 100)
                .await
                .expect("FETCH应成功");

            found_count = envelopes
                .iter()
                .filter(|e| {
                    e.subject
                        .as_ref()
                        .map_or(false, |s| s.starts_with("batch-test-"))
                })
                .count();

            if found_count >= batch_size {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        assert!(
            found_count >= batch_size,
            "应能收到所有 {batch_size} 封邮件，实际收到 {found_count}"
        );
        eprintln!("成功接收 {found_count} 封邮件");
    }
}
