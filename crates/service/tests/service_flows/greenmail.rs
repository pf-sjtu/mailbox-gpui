use super::{account, isolated_profile, request};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{
    Account, AccountServerConfig, AppConfig, AppPaths, CredentialKind, CredentialTarget,
    ImapAuthKind, MailServerPreset, OutboxOperation, OutboxOperationKind, OutboxOperationStatus,
    ProtocolKind, SecretStore, SocketSecurity, SpecialUse, SyncPreferences,
};
use mailbox_service::{account as accounts, message as mail, platform::AppHost, sync_commands};
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::json;
use std::{fs, path::Path, time::Duration};
use uuid::Uuid;

#[path = "greenmail_fixture.rs"]
mod fixture;
use fixture::{EMAIL, PASSWORD, greenmail};

async fn assert_remote_attachment(message_id: Uuid, downloads: &Path) {
    use sync_commands::attachment::{message_attachment_save, remote::message_attachment_list};
    let listing = message_attachment_list(request(json!({"message_id": message_id})))
        .await
        .unwrap();
    let attachment = listing
        .attachments
        .iter()
        .find(|row| row.filename == "fixture.bin")
        .expect("GreenMail BODYSTRUCTURE 应包含附件");
    assert!(!listing.requires_full);
    let downloaded = message_attachment_save(request(json!({
        "message_id": message_id, "filename": "fixture.bin",
        "remote_attachment_id": attachment.remote_attachment_id
    })))
    .await
    .unwrap();
    let output = std::path::PathBuf::from(downloaded.path);
    assert!(output.starts_with(downloads));
    assert_eq!(fs::read(output).unwrap(), [0, 1, 2]);
}

async fn drain_successful_outbox(store: &MailboxStore) {
    for _ in 0..8 {
        if store.list_pending_outbox_operations(10).unwrap().is_empty() {
            return;
        }
        mailbox_service::outbox_worker::outbox_replay_now()
            .await
            .unwrap();
    }
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

async fn assert_rule_relay(
    store: &MailboxStore,
    remote: &AsyncImapClient,
    owner: Uuid,
    source: Uuid,
) {
    use mailbox_service::rules::{rule_forward_send, vacation_reply_send};
    let forward = |hops| {
        rule_forward_send(request(json!({
            "account_id": owner, "message_id": source, "target": EMAIL, "max_hops": hops,
        })))
    };
    let blocked = forward(0).await.unwrap();
    assert!(!blocked.sent);
    assert_eq!(blocked.reason, "BlockedHopLimit");
    let sent = forward(1).await.unwrap();
    assert!(sent.sent);
    assert_eq!(sent.reason, "forwarded");
    assert!(
        store
            .rule_action_already_applied(source, "forward", EMAIL)
            .unwrap()
    );
    let duplicate = forward(1).await.unwrap();
    assert!(!duplicate.sent);
    assert_eq!(duplicate.reason, "AlreadyForwarded");

    let vacation = |now| {
        vacation_reply_send(request(json!({
            "account_id": owner, "message_id": source, "vacation_body": "Synthetic out of office",
            "active": true, "now_epoch_secs": now, "dedup_window_secs": 3600,
        })))
    };
    let sent = vacation(100).await.unwrap();
    assert!(sent.sent);
    assert_eq!(sent.reason, "replied");
    let duplicate = vacation(200).await.unwrap();
    assert!(!duplicate.sent);
    assert_eq!(duplicate.reason, "AlreadyReplied");

    let mailbox = remote
        .fetch_envelopes(EMAIL, PASSWORD, "INBOX", 0, 10)
        .await
        .unwrap();
    for (prefix, header, body) in [
        (
            "Fwd:",
            mailbox_core::FORWARD_MARKER_HEADER,
            "Loopback transport",
        ),
        ("Re:", "Auto-Submitted", "Synthetic out of office"),
    ] {
        let matched: Vec<_> = mailbox
            .iter()
            .filter(|mail| {
                mail.subject
                    .as_deref()
                    .is_some_and(|subject| subject.starts_with(prefix))
            })
            .collect();
        assert_eq!(matched.len(), 1, "{mailbox:?}");
        let raw = remote
            .fetch_message_body(
                EMAIL,
                PASSWORD,
                "INBOX",
                matched[0].uid,
                ImapAuthKind::Password,
            )
            .await
            .unwrap();
        let mime = mail_parser::MessageParser::default().parse(&raw).unwrap();
        assert!(mime.body_text(0).unwrap().contains(body));
        let raw = String::from_utf8(raw).unwrap();
        assert!(
            mailbox_core::parse_rfc822_headers(&raw)
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(header))
        );
    }
}

async fn assert_uncertain_flag_writeback(store: &MailboxStore, owner: Uuid, message: Uuid) {
    let queue = |seen| {
        let id = Uuid::new_v4();
        store
            .enqueue_outbox_operation(&OutboxOperation {
                id,
                account_id: owner,
                kind: OutboxOperationKind::SetFlags,
                payload_json: json!({"message_id": message, "seen": seen, "flagged": true})
                    .to_string(),
                status: OutboxOperationStatus::Pending,
                retry_count: 0,
                last_error_json: None,
            })
            .unwrap();
        store
            .require_outbox_operation_remote_verification(id, r#"{"code":"FIXTURE_UNKNOWN"}"#)
            .unwrap();
        id
    };
    let confirmed = queue(true);
    let conflicting = queue(false);
    for _ in 0..2 {
        mailbox_service::outbox_worker::outbox_replay_now()
            .await
            .unwrap();
    }
    let pending = store
        .list_outbox_operations_requiring_verification(10)
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_ne!(pending[0].id, confirmed);
    assert_eq!(pending[0].id, conflicting);
    assert_eq!(
        pending[0].last_error_json.as_deref(),
        Some(r#"{"code":"OUTBOX_IMAP_FLAGS_MISMATCH"}"#)
    );
}

#[tokio::test]
#[ignore = "需本机 Java 和 GreenMail，供专项回环验证"]
#[allow(
    clippy::too_many_lines,
    reason = "在同一封邮件上核对预览、完整正文和失效附件授权"
)]
async fn large_reader_caches_preview_and_rejects_stale_attachment_grant() {
    use sync_commands::attachment::{message_attachment_save, remote::message_attachment_list};
    let Some(paths) = isolated_profile(
        "greenmail::large_reader_caches_preview_and_rejects_stale_attachment_grant",
    ) else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let (_sandbox, imaps, smtps) = greenmail(directory.path()).await;
    let (db, owner) = configure_account(&paths, imaps, smtps);
    mailbox_service::start_services(AppHost::headless(), true);
    let content = vec![0x4e; 1024 * 1024];
    let subject = "Large adaptive reader fixture";
    mail::compose_send(request(json!({
        "account_id": owner.id, "to": [{"address": EMAIL}], "subject": subject,
        "text_body": "Reader can render this text without loading the large attachment.",
        "attachments": [{"filename": "large.bin", "mime_type": "application/octet-stream", "content_base64": STANDARD.encode(&content)}]
    }))).await.unwrap();
    sync_commands::account_sync_now(request(json!({"account_id": owner.id, "lookback_days": 1})))
        .await
        .unwrap();
    let inbox = db
        .list_folders(owner.id)
        .unwrap()
        .into_iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Inbox))
        .unwrap();
    let id = db
        .list_message_envelopes_by_folder(inbox.id, 10, 0)
        .unwrap()
        .into_iter()
        .find(|message| message.subject == subject)
        .unwrap()
        .id;
    assert!(
        sync_commands::message_get_body_preview(id)
            .await
            .unwrap()
            .is_none()
    );
    let open = || {
        sync_commands::message_open_reader(request(
            json!({"message_id": id, "request_id": Uuid::new_v4()}),
        ))
    };
    let sync_commands::ReaderBodyResult::Preview { preview } = open().await.unwrap() else {
        panic!("大附件邮件应先返回正文预览");
    };
    assert!(
        preview
            .text
            .contains("without loading the large attachment")
    );
    assert!(!preview.full_body_unavailable);
    assert_eq!(
        sync_commands::message_get_body_preview(id)
            .await
            .unwrap()
            .unwrap()
            .text,
        preview.text
    );
    let sync_commands::ReaderBodyResult::Preview { preview: cached } = open().await.unwrap() else {
        panic!("重开仍应使用轻正文缓存");
    };
    assert_eq!(cached.text, preview.text);
    assert!(!db.message_envelope(id).unwrap().seen);
    assert!(db.message_body_ref_state(id).unwrap().unwrap().1);

    let listing = message_attachment_list(request(json!({"message_id": id})))
        .await
        .unwrap();
    assert!(!listing.requires_full);
    assert_eq!(listing.attachments.len(), 1);
    let attachment = &listing.attachments[0];
    assert_eq!(attachment.filename, "large.bin");
    let downloads = paths
        .config_dir()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("Downloads");
    fs::create_dir(&downloads).unwrap();
    let save = |message_id| {
        message_attachment_save(request(json!({
            "message_id": message_id, "filename": "large.bin", "remote_attachment_id": attachment.remote_attachment_id
        })))
    };
    assert!(save(Uuid::new_v4()).await.is_err());
    let saved = save(id).await.unwrap();
    assert_eq!(fs::read(saved.path).unwrap(), content);
    assert!(db.message_body_ref_state(id).unwrap().unwrap().1);
    let full = sync_commands::message_get_body(request(json!({"message_id": id})))
        .await
        .unwrap();
    assert!(full.downloaded);
    assert!(full.text.contains(preview.text.trim()));
    assert_eq!(full.attachments[0].filename, "large.bin");
    assert!(!db.message_body_ref_state(id).unwrap().unwrap().1);
    assert!(
        sync_commands::message_get_body_preview(id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!db.message_envelope(id).unwrap().seen);
    db.delete_imap_message_uid(id).unwrap();
    let error = save(id).await.err().expect("旧令牌必须失效");
    assert!(
        error.to_string().contains("ATTACHMENT_REMOTE_CHANGED"),
        "{error:?}"
    );
    assert_eq!(fs::read_dir(downloads).unwrap().count(), 1);
    mailbox_service::shutdown_services();
}

#[tokio::test]
#[ignore = "需本机 Java 和 GreenMail，供专项回环验证"]
#[allow(
    clippy::too_many_lines,
    reason = "对同一回环邮箱完整核对文件夹、草稿和拒绝后的回放状态"
)]
async fn imap_outbox_replays_folder_and_draft_writes_and_retains_rejection() {
    use mailbox_service::folder;
    let Some(paths) = isolated_profile(
        "greenmail::imap_outbox_replays_folder_and_draft_writes_and_retains_rejection",
    ) else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let (_sandbox, imaps, smtps) = greenmail(directory.path()).await;
    let (db, owner) = configure_account(&paths, imaps, smtps);
    mailbox_service::start_services(AppHost::headless(), true);
    let remote = AsyncImapClient::new(ImapConnectionConfig {
        account_id: owner.id,
        host: "127.0.0.1".to_owned(),
        port: imaps,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(5),
    });
    let inbox = remote
        .list_folders(EMAIL, PASSWORD)
        .await
        .unwrap()
        .into_iter()
        .find(|folder| folder.path.eq_ignore_ascii_case("INBOX"))
        .unwrap();
    let delimiter = remote.discover_separator(EMAIL, PASSWORD).await.unwrap();
    db.persist_imap_folder_discovery(owner.id, &[(inbox, delimiter)])
        .unwrap();
    let create = |name: &str, special_use: Option<&str>| {
        folder::folder_create(request(json!({
            "account_id": owner.id, "parent_path": "", "name": name, "separator": "/",
            "local_only": false, "special_use": special_use
        })))
        .unwrap()
    };
    let drafts = create("Drafts", Some("drafts"));
    let work = create("Projects", None);
    assert!(drafts.queued_sync_operation_id.is_some());
    assert!(work.queued_sync_operation_id.is_some());
    drain_successful_outbox(&db).await;
    let work_id = &work.folder_id;
    folder::folder_rename(request(
        json!({"folder_id": work_id, "new_name": "Work", "separator": "/"}),
    ))
    .unwrap();
    drain_successful_outbox(&db).await;
    folder::folder_set_subscription(request(json!({"folder_id": work_id, "subscribed": false})))
        .unwrap();
    drain_successful_outbox(&db).await;
    let folders = remote.list_folders(EMAIL, PASSWORD).await.unwrap();
    assert!(folders.iter().any(|folder| folder.path == "Work"));
    assert!(
        !db.folder_by_id(Uuid::parse_str(work_id).unwrap())
            .unwrap()
            .subscribed
    );
    assert!(!folders.iter().any(|folder| folder.path == "Projects"));

    let draft = mail::compose_save_draft(request(json!({
        "account_id": owner.id, "to": [{"address": EMAIL}], "subject": "Loopback saved draft", "text_body": "Draft stays editable"
    }))).unwrap();
    drain_successful_outbox(&db).await;
    let draft_id = Uuid::parse_str(&draft.draft_message_id).unwrap();
    let mapping = db.imap_uid_by_message_id(draft_id).unwrap().unwrap();
    assert_eq!(mapping.folder_id.to_string(), drafts.folder_id);
    assert!(
        remote
            .fetch_verified_uid_flags(
                EMAIL,
                PASSWORD,
                "Drafts",
                mapping.uid,
                mapping.uid_validity,
                ImapAuthKind::Password
            )
            .await
            .unwrap()
            .is_some()
    );
    let copy_request = request(json!({"message_id": draft_id, "target_folder_id": work_id}));
    let copied = tokio::task::spawn_blocking(move || mail::message_copy(copy_request))
        .await
        .unwrap()
        .unwrap();
    assert!(copied.queued_sync_operation_id.is_some());
    drain_successful_outbox(&db).await;
    let copy_id = Uuid::parse_str(&copied.message_id).unwrap();
    let copy_mapping = db.imap_uid_by_message_id(copy_id).unwrap().unwrap();
    assert_ne!(copy_mapping.folder_id, mapping.folder_id);
    assert!(
        remote
            .fetch_verified_uid_flags(
                EMAIL,
                PASSWORD,
                "Work",
                copy_mapping.uid,
                copy_mapping.uid_validity,
                ImapAuthKind::Password
            )
            .await
            .unwrap()
            .is_some()
    );

    // GreenMail 2.1.8 删除刚被其他会话 EXAMINE 的目录时会在服务端清理回调内崩溃。
    // 使用从未被 SELECT/EXAMINE 的空目录独立验证 DELETE 回写。
    let empty = create("EmptyFolder", None);
    drain_successful_outbox(&db).await;
    let removed = folder::folder_delete(request(json!({"folder_id": empty.folder_id}))).unwrap();
    assert!(removed.queued_sync_operation_id.is_some());
    drain_successful_outbox(&db).await;
    assert!(
        !remote
            .list_folders(EMAIL, PASSWORD)
            .await
            .unwrap()
            .iter()
            .any(|folder| folder.path == "EmptyFolder")
    );
    assert!(db.list_pending_outbox_operations(10).unwrap().is_empty());

    let broken = create("Remote mismatch", None);
    drain_successful_outbox(&db).await;
    remote
        .delete_folder(EMAIL, PASSWORD, "Remote mismatch", ImapAuthKind::Password)
        .await
        .unwrap();
    let rejected = folder::folder_rename(request(json!({
        "folder_id": broken.folder_id, "new_name": "Remote rejected", "separator": "/"
    })))
    .unwrap();
    mailbox_service::outbox_worker::outbox_replay_now()
        .await
        .unwrap();
    let rejected_id = Uuid::parse_str(rejected.queued_sync_operation_id.as_ref().unwrap()).unwrap();
    let failed = db
        .list_outbox_operations_requiring_attention(10)
        .unwrap()
        .into_iter()
        .chain(db.list_pending_outbox_operations(10).unwrap())
        .find(|operation| operation.id == rejected_id)
        .expect("失配的远端操作需要保留");
    let error: serde_json::Value =
        serde_json::from_str(failed.last_error_json.as_deref().unwrap()).unwrap();
    assert_eq!(error["code"], "IMAP_COMMAND_FAILED");
    assert_eq!(failed.retry_count, 1);
    assert!(
        !remote
            .list_folders(EMAIL, PASSWORD)
            .await
            .unwrap()
            .iter()
            .any(|folder| folder.path == "Remote rejected")
    );
    mailbox_service::shutdown_services();
}

async fn assert_archive_restore(store: &MailboxStore, id: Uuid, validity: u64) {
    use sync_commands::archive::{message_find_remote_copy, message_restore_remote_copy};
    store.delete_imap_message_uid(id).unwrap();
    let before = store.message_envelope(id).unwrap();
    let reader = sync_commands::message_open_reader(request(json!({"message_id": id})))
        .await
        .unwrap();
    let sync_commands::ReaderBodyResult::Archive {
        archive,
        body: Some(body),
        ..
    } = reader
    else {
        panic!("失去远端映射后应仍可读取本地归档");
    };
    assert!(archive.can_find_remote);
    assert!(body.text.contains("Loopback transport"));
    let find = || message_find_remote_copy(request(json!({"message_id": id})));
    let restore = || message_restore_remote_copy(request(json!({"message_id": id})));
    assert_eq!(find().await.unwrap().status, "server_only");
    let restored = restore().await.unwrap();
    let copy_id = restored.message_id.unwrap();
    assert_eq!(restored.status, "found");
    assert_ne!(copy_id, id);
    assert_eq!(restore().await.unwrap().message_id, Some(copy_id));
    assert_eq!(find().await.unwrap().message_id, Some(copy_id));
    assert_eq!(
        store
            .imap_uid_by_message_id(copy_id)
            .unwrap()
            .unwrap()
            .uid_validity,
        validity
    );
    assert_eq!(store.message_envelope(id).unwrap(), before);
}

fn configure_account(paths: &AppPaths, imaps: u16, smtps: u16) -> (MailboxStore, Account) {
    let mut config = AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        ..AppConfig::default()
    };
    config.notifications = Some(mailbox_core::NotificationSettings {
        system_enabled: false,
        sound_enabled: false,
    });
    config.save_to_paths(paths).unwrap();
    let db = MailboxStore::open_app_database(paths).unwrap();
    let owner = account(&db, EMAIL, ProtocolKind::ImapSmtp);
    let preset = |port| MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port,
        security: SocketSecurity::Ssl,
    };
    db.upsert_account_server_config(&AccountServerConfig {
        account_id: owner.id,
        source: "manual_override".to_owned(),
        domain: "example.test".to_owned(),
        incoming: preset(imaps),
        outgoing: preset(smtps),
        auth_hint: "app_password".to_owned(),
        incoming_username: None,
        outgoing_username: None,
    })
    .unwrap();
    for kind in [CredentialKind::ImapPassword, CredentialKind::SmtpPassword] {
        AppSecretStore
            .set_secret(&CredentialTarget::new(owner.id, kind), PASSWORD)
            .unwrap();
    }
    accounts::identity_upsert(request(json!({
        "account_id": owner.id, "display_name": "Loopback", "email": EMAIL, "is_default": true
    })))
    .unwrap();
    (db, owner)
}

#[tokio::test]
#[ignore = "需本机 Java 和 tools/sandbox 中的 GreenMail，供专项回环验证"]
#[allow(
    clippy::too_many_lines,
    reason = "串联一封回环邮件的收发、读取、旗标核验和归档恢复"
)]
async fn smtp_imap_reader_and_flag_replay_roundtrip() {
    let Some(paths) = isolated_profile("greenmail::smtp_imap_reader_and_flag_replay_roundtrip")
    else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let (_sandbox, imaps, smtps) = greenmail(directory.path()).await;
    let (db, owner) = configure_account(&paths, imaps, smtps);
    mailbox_service::start_services(AppHost::headless(), true);
    let target = CredentialTarget::new(owner.id, CredentialKind::ImapPassword);
    AppSecretStore
        .set_secret(&target, "rejected-loopback-password")
        .unwrap();
    let revalidate = || sync_commands::account_revalidate(request(json!({"account_id": owner.id})));
    let failed = revalidate().await.unwrap();
    assert!(!failed.imap_ok);
    assert_eq!(
        db.account_by_id(owner.id).unwrap().unwrap().status,
        mailbox_core::AccountStatus::NeedsAuth
    );
    AppSecretStore.set_secret(&target, PASSWORD).unwrap();
    let restored = revalidate().await.unwrap();
    assert!(restored.imap_ok);
    assert_eq!(restored.status, "active");
    let sent = mail::compose_send(request(json!({
        "account_id": owner.id, "to": [{"address": EMAIL}], "subject": "GreenMail service roundtrip",
        "text_body": "Loopback transport preserves this body.",
        "attachments": [{"filename": "fixture.bin", "mime_type": "application/octet-stream", "content_base64": "AAEC"}]
    }))).await.unwrap();
    assert!(sent.receipt_id.is_some());
    let report = sync_commands::account_sync_now(request(json!({
        "account_id": owner.id, "lookback_days": 1
    })))
    .await
    .unwrap();
    assert!(report.total_inserted >= 1);
    let inbox = db
        .list_folders(owner.id)
        .unwrap()
        .into_iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Inbox))
        .unwrap();
    let messages = db
        .list_message_envelopes_by_folder(inbox.id, 10, 0)
        .unwrap();
    let message = messages
        .iter()
        .find(|message| message.subject == "GreenMail service roundtrip")
        .unwrap();
    let downloads = paths
        .config_dir()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("Downloads");
    fs::create_dir(&downloads).unwrap();
    assert_remote_attachment(message.id, &downloads).await;
    let cache_miss = sync_commands::message_get_body(request(json!({"message_id": message.id})))
        .await
        .unwrap();
    assert!(cache_miss.downloaded);
    assert!(
        cache_miss
            .text
            .contains("Loopback transport preserves this body.")
    );
    assert_eq!(cache_miss.attachments[0].filename, "fixture.bin");
    let cache_hit = sync_commands::message_get_body(request(json!({"message_id": message.id})))
        .await
        .unwrap();
    assert!(!cache_hit.downloaded);
    assert_eq!(cache_hit.text, cache_miss.text);
    let queued = mail::message_update_flags(request(json!({
        "message_id": message.id, "seen": true, "flagged": true
    })))
    .await
    .unwrap();
    assert!(queued.queued_sync_operation_id.is_some());
    for _ in 0..3 {
        mailbox_service::outbox_worker::outbox_replay_now()
            .await
            .unwrap();
    }
    let mapping = db.imap_uid_by_message_id(message.id).unwrap().unwrap();
    let remote = AsyncImapClient::new(ImapConnectionConfig {
        account_id: owner.id,
        host: "127.0.0.1".to_owned(),
        port: imaps,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(5),
    });
    assert!(db.list_pending_outbox_operations(10).unwrap().is_empty());
    assert_uncertain_flag_writeback(&db, owner.id, message.id).await;
    let flags = remote
        .fetch_verified_uid_flags(
            EMAIL,
            PASSWORD,
            &inbox.path,
            mapping.uid,
            mapping.uid_validity,
            ImapAuthKind::Password,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(flags.seen && flags.flagged);
    assert_rule_relay(&db, &remote, owner.id, message.id).await;
    assert_archive_restore(&db, message.id, mapping.uid_validity).await;
    mailbox_service::shutdown_services();
}
