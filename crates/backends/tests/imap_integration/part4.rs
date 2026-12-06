#[cfg(feature = "insecure-tls-sandbox")]
use super::*;

// ============================================================
// 测试4: IMAP IDLE 推送 + 取消（imap-idle-inbox change）
// ============================================================

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox"]
async fn idle_wait_wakes_on_new_delivery() {
    #[cfg(feature = "insecure-tls-sandbox")]
    {
        use mailbox_backends::{
            OutboundMessage,
            imap::{AsyncImapClient, ImapConnectionConfig, ImapIdleOutcome},
            smtp::{SmtpAuth, SmtpClient, SmtpConnectionConfig},
        };
        use mailbox_core::{ImapAuthKind, SocketSecurity};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        use std::time::{Duration, Instant};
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

        // 1) 后台进入 IDLE；2s 后经 SMTP 投递一封新邮件
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let user = config.username.clone();
        let pass = config.password.clone();
        let idle_task = tokio::spawn(async move {
            let started = Instant::now();
            let outcome = imap
                .idle_wait_once(
                    &user,
                    &pass,
                    "INBOX",
                    ImapAuthKind::Password,
                    Duration::from_secs(60),
                    move || stop_flag.load(Ordering::Acquire),
                )
                .await;
            (outcome, started.elapsed())
        });

        tokio::time::sleep(Duration::from_secs(2)).await;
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
            &OutboundMessage {
                from: addr(&config.username),
                to: vec![addr(&config.username)],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: format!("idle-wake-{}", Uuid::new_v4()),
                text_body: "IDLE 唤醒测试".to_owned(),
                html_body: None,
                attachments: Vec::new(),
                request_read_receipt: false,
                extra_headers: Vec::new(),
            },
        )
        .expect("SMTP发送应成功");

        let (outcome, elapsed) = tokio::time::timeout(Duration::from_secs(45), idle_task)
            .await
            .expect("IDLE 不应挂死")
            .expect("idle task join");
        eprintln!("IDLE outcome={outcome:?} elapsed={elapsed:?}");
        assert!(
            matches!(outcome, Ok(ImapIdleOutcome::Notified)),
            "投递应触发 IDLE Notified，实际 {outcome:?}"
        );
        assert!(elapsed < Duration::from_secs(30), "唤醒应远快于续约超时");
    }
}

#[tokio::test]
#[ignore = "需真实 IMAP 沙箱 + --features insecure-tls-sandbox"]
async fn idle_wait_cancel_interrupts_promptly() {
    #[cfg(feature = "insecure-tls-sandbox")]
    {
        use mailbox_backends::imap::{AsyncImapClient, ImapConnectionConfig, ImapIdleOutcome};
        use mailbox_core::{ImapAuthKind, SocketSecurity};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        use std::time::{Duration, Instant};
        use uuid::Uuid;

        use self::sandbox_helpers::load_config;

        let config = load_config();
        let imap = AsyncImapClient::new(ImapConnectionConfig {
            account_id: Uuid::new_v4(),
            host: config.host.clone(),
            port: config.imaps_port,
            security: SocketSecurity::Ssl,
            timeout: Duration::from_secs(10),
        });
        // 用全新空夹隔离：INBOX 可能有上一用例投递触发的 EXISTS 推送。
        let mailbox = format!("idle-cancel-{}", Uuid::new_v4());
        imap.create_folder(
            &config.username,
            &config.password,
            &mailbox,
            ImapAuthKind::Password,
        )
        .await
        .expect("CREATE 应成功");
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let started = Instant::now();
        let waiter = tokio::spawn(async move {
            imap.idle_wait_once(
                &config.username,
                &config.password,
                &mailbox,
                ImapAuthKind::Password,
                Duration::from_secs(600),
                move || flag.load(Ordering::Acquire),
            )
            .await
        });
        // 1s 后置取消标志；看门狗 10s 内应中断本轮 IDLE。
        tokio::time::sleep(Duration::from_secs(1)).await;
        stop.store(true, Ordering::Release);
        let outcome = tokio::time::timeout(Duration::from_secs(30), waiter)
            .await
            .expect("取消应在看门狗粒度内生效")
            .expect("idle task join");
        eprintln!("cancel outcome={outcome:?} elapsed={:?}", started.elapsed());
        assert!(
            matches!(outcome, Ok(ImapIdleOutcome::Timeout)),
            "取消映射为 Timeout/ManualInterrupt，实际 {outcome:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(25),
            "取消不应等到 600s 超时"
        );
    }
}
