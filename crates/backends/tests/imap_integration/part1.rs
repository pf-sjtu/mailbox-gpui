#[cfg(feature = "insecure-tls-sandbox")]
use super::*;

// ============================================================
// 测试1: 文件夹操作（CREATE/DELETE/RENAME）
// ============================================================

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox"]
async fn folder_crud_operations() {
    #[cfg(feature = "insecure-tls-sandbox")]
    {
        use mailbox_backends::imap::{AsyncImapClient, ImapConnectionConfig};
        use mailbox_core::SocketSecurity;
        use std::time::Duration;
        use uuid::Uuid;

        use self::sandbox_helpers::load_config;

        let config = load_config();
        let timeout = Duration::from_secs(10);

        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });

        // 1) 列出初始文件夹
        let initial_folders = imap
            .list_folders(&config.username, &config.password)
            .await
            .expect("初始LIST应成功");
        eprintln!("初始文件夹数: {}", initial_folders.len());

        // 2) 创建新文件夹
        let test_folder = format!("test-folder-{}", Uuid::new_v4());
        imap.create_folder(
            &config.username,
            &config.password,
            &test_folder,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("CREATE应成功");
        eprintln!("已创建文件夹: {test_folder}");

        // 3) 验证文件夹已创建
        let folders_after_create = imap
            .list_folders(&config.username, &config.password)
            .await
            .expect("创建后LIST应成功");
        assert!(
            folders_after_create.iter().any(|f| f.path == test_folder),
            "创建后应能list到新文件夹"
        );

        // 4) 重命名文件夹
        let renamed_folder = format!("renamed-folder-{}", Uuid::new_v4());
        imap.rename_folder(
            &config.username,
            &config.password,
            &test_folder,
            &renamed_folder,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("RENAME应成功");
        eprintln!("已重命名: {test_folder} -> {renamed_folder}");

        // 5) 验证重命名成功
        let folders_after_rename = imap
            .list_folders(&config.username, &config.password)
            .await
            .expect("重命名后LIST应成功");
        assert!(
            folders_after_rename
                .iter()
                .any(|f| f.path == renamed_folder),
            "重命名后应能list到新文件夹名"
        );
        assert!(
            !folders_after_rename.iter().any(|f| f.path == test_folder),
            "旧文件夹名不应再存在"
        );

        // 6) 删除文件夹
        imap.delete_folder(
            &config.username,
            &config.password,
            &renamed_folder,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("DELETE应成功");
        eprintln!("已删除文件夹: {renamed_folder}");

        // 7) 验证删除成功
        let folders_after_delete = imap
            .list_folders(&config.username, &config.password)
            .await
            .expect("删除后LIST应成功");
        assert!(
            !folders_after_delete
                .iter()
                .any(|f| f.path == renamed_folder),
            "删除后文件夹不应存在"
        );
    }
}

// ============================================================
// 测试2: 邮件标志操作（已读/标星/删除）
// ============================================================

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox"]
#[allow(clippy::too_many_lines)] // 端到端沙箱流程,按步骤线性展开更可读。
async fn message_flag_operations() {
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

        // 1) 发送测试邮件
        let subject = format!("flag-test-{}", Uuid::new_v4());
        let draft = OutboundMessage {
            from: addr(&config.username),
            to: vec![addr(&config.username)],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            text_body: "标志操作测试邮件".to_owned(),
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

        // 2) 等待邮件到达并获取UID
        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout,
        });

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

        // 3) 设置已读标志（\Seen）
        imap.set_flag(
            &config.username,
            &config.password,
            "INBOX",
            uid,
            "\\Seen",
            true,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("设置\\Seen应成功");
        eprintln!("已设置\\Seen标志: UID={uid}");

        // 4) 验证标志已设置
        let flags_list = imap
            .fetch_uid_flags(
                &config.username,
                &config.password,
                "INBOX",
                uid,
                uid,
                None,
                mailbox_core::ImapAuthKind::Password,
            )
            .await
            .expect("获取标志应成功");
        assert!(!flags_list.is_empty(), "应能获取到标志");
        assert!(flags_list[0].seen, "应包含\\Seen标志");

        // 5) 设置标星标志（\Flagged）
        imap.set_flag(
            &config.username,
            &config.password,
            "INBOX",
            uid,
            "\\Flagged",
            true,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("设置\\Flagged应成功");
        eprintln!("已设置\\Flagged标志: UID={uid}");

        // 6) 验证标星标志
        let flags_list = imap
            .fetch_uid_flags(
                &config.username,
                &config.password,
                "INBOX",
                uid,
                uid,
                None,
                mailbox_core::ImapAuthKind::Password,
            )
            .await
            .expect("获取标志应成功");
        assert!(!flags_list.is_empty(), "应能获取到标志");
        assert!(flags_list[0].flagged, "应包含\\Flagged标志");

        // 7) 清除已读标志
        imap.set_flag(
            &config.username,
            &config.password,
            "INBOX",
            uid,
            "\\Seen",
            false,
            mailbox_core::ImapAuthKind::Password,
        )
        .await
        .expect("清除\\Seen应成功");
        eprintln!("已清除\\Seen标志: UID={uid}");

        // 8) 验证标志已清除
        let flags_list = imap
            .fetch_uid_flags(
                &config.username,
                &config.password,
                "INBOX",
                uid,
                uid,
                None,
                mailbox_core::ImapAuthKind::Password,
            )
            .await
            .expect("获取标志应成功");
        assert!(!flags_list.is_empty(), "应能获取到标志");
        assert!(!flags_list[0].seen, "不应包含\\Seen标志");
        assert!(flags_list[0].flagged, "应仍包含\\Flagged标志");
    }
}
