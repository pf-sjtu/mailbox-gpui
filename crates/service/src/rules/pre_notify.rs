//! 新邮件同步落库后、唤醒通知前的 L0 分类与原生规则执行闭环。

use super::*;
use mailbox_core::{ClassifyInput, L0ClassifyRecord, classify_message_l0};

/// 在 `NOTIFICATION_WAKE` 之前对指定账户执行 L0 分类、原生规则执行与通知意图抑制。
///
/// 1. 批量加载未分类邮件并运行毫秒级 L0 分类（含 OTP 提取与硬优先级），落库时尊重 `category_override`；
/// 2. 执行账户启用的 `mail_rules`（通过 `rule_applied_actions` 幂等防重）；
/// 3. 将已被规则移出 Inbox / 标读 / 删除 / 标垃圾 / 跳过通知的待发 `notification_intents` 置为 `suppressed`。
pub(crate) async fn run_pre_notify_triage_and_rules(account_id: Uuid) {
    let Ok(paths) = AppPaths::default_paths() else {
        return;
    };
    let Ok(config) = AppConfig::load_from_paths(&paths) else {
        return;
    };
    let Ok(db) = crate::database::service() else {
        return;
    };
    let outcome = db
        .write(move |store| {
            run_pre_notify_triage_and_rules_with_store(store, &config, &paths, account_id).map_err(
                |error| mailbox_core::AppError::Storage {
                    code: "PRE_NOTIFY_RULE_ERROR".to_owned(),
                    message: error,
                    retryable: false,
                },
            )
        })
        .await;
    if let Ok(applied) = outcome {
        for (message_id, target) in applied.pending_forwards {
            if let Ok(res) = send_rule_forward(account_id, message_id, &target, None).await
                && res.sent
            {
                let norm = mailbox_core::normalize_email(&target);
                let _ = db
                    .write(move |store| {
                        store.record_rule_action(
                            message_id,
                            mailbox_core::RuleActionKind::Forward.as_str(),
                            &norm,
                        )
                    })
                    .await;
            }
        }
    }
}

/// 在给定 `MailboxStore` 上同步执行 L0 分类、原生规则与待发通知抑制（供生产与测试共用）。
pub(crate) fn run_pre_notify_triage_and_rules_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    paths: &AppPaths,
    account_id: Uuid,
) -> Result<InboxRecentApplyOutcome, String> {
    let blobs = BlobStore::open_app_blobs(paths).ok();
    let records = store
        .list_recent_messages_for_l0(account_id, 500)
        .map_err(|error| error.to_string())?;
    for record in records {
        let (headers, body_preview, has_calendar) = load_l0_blob_signals(blobs.as_ref(), &record);
        let input = ClassifyInput {
            from_address: &record.from_address,
            from_display_name: record.from_display_name.as_deref(),
            subject: &record.subject,
            snippet: &record.snippet,
            body_preview: body_preview.as_deref(),
            headers: &headers,
            in_reply_to: record.in_reply_to.as_deref(),
            references_ids: record.references_ids.as_deref(),
            has_user_replied_in_thread: record.has_user_replied_in_thread,
            is_vip: record.is_vip,
            is_known_contact: record.is_known_contact,
            has_calendar_invite: has_calendar,
            has_attachments: record.has_attachment,
        };
        let classified = classify_message_l0(&input);
        let _ = store.apply_l0_classification(record.message_id, &classified);
    }

    let outcome = apply_inbox_recent_with_store(store, config, paths, account_id, 500)?;
    store
        .suppress_rule_handled_notification_intents(account_id)
        .map_err(|error| error.to_string())?;
    Ok(outcome)
}

fn load_l0_blob_signals(
    blobs: Option<&BlobStore>,
    record: &L0ClassifyRecord,
) -> (Vec<(String, String)>, Option<String>, bool) {
    let Some(blobs) = blobs else {
        return (Vec::new(), None, false);
    };
    let Some(body_ref) = record.body_ref.as_deref() else {
        return (Vec::new(), None, false);
    };
    if body_ref.starts_with("ews-item:") {
        return (Vec::new(), None, false);
    }
    let Ok(bytes) = blobs.read(body_ref) else {
        return (Vec::new(), None, false);
    };
    if bytes.first() == Some(&b'{') {
        return (Vec::new(), None, false);
    }
    let text = String::from_utf8_lossy(&bytes);
    let headers = mailbox_core::parse_rfc822_headers(&text);
    let has_calendar = text.contains("text/calendar") || text.contains("BEGIN:VCALENDAR");
    let body_preview = text
        .split_once("\r\n\r\n")
        .or_else(|| text.split_once("\n\n"))
        .map(|(_, body)| body.chars().take(2048).collect::<String>());
    (headers, body_preview, has_calendar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::{
        Account, AccountStatus, AuthType, ConditionField, ConditionOp, EmailAddress, Folder,
        MailRule, MessageEnvelope, NewMailNotification, ProtocolKind, RuleAction, RuleActionKind,
        RuleCondition, RuleMatchKind, SpecialUse,
    };

    #[test]
    fn pre_notify_classifies_l0_runs_rules_idempotently_and_suppresses_intents() {
        let store = MailboxStore::open(":memory:").expect("open");
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_home_dir(temp.path());
        let config = AppConfig::default();

        let account = Account {
            id: Uuid::new_v4(),
            email: "user@example.com".to_owned(),
            display_name: "User".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        };
        let inbox = Folder {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "INBOX".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        };
        let archive = Folder {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "Archive".to_owned(),
            path: "Archive".to_owned(),
            special_use: Some(SpecialUse::Archive),
            subscribed: true,
            parent_id: None,
        };
        store.insert_account(&account).unwrap();
        store.insert_folder(&inbox).unwrap();
        store.insert_folder(&archive).unwrap();

        let ruled_msg = MessageEnvelope {
            id: Uuid::new_v4(),
            account_id: account.id,
            folder_id: inbox.id,
            from: EmailAddress {
                display_name: Some("Promo".to_owned()),
                address: "promo@ads.example".to_owned(),
            },
            subject: "Big sale".to_owned(),
            snippet: "验证码：882910".to_owned(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: Some(crate::runtime::now()),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        };
        let keep_msg = MessageEnvelope {
            id: Uuid::new_v4(),
            account_id: account.id,
            folder_id: inbox.id,
            from: EmailAddress {
                display_name: Some("Boss".to_owned()),
                address: "boss@company.example".to_owned(),
            },
            subject: "Project plan".to_owned(),
            snippet: "Please review".to_owned(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: Some(crate::runtime::now()),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        };
        store.insert_message_envelope(&ruled_msg).unwrap();
        store.insert_message_envelope(&keep_msg).unwrap();

        store
            .upsert_mail_rule(&MailRule {
                id: Uuid::new_v4(),
                account_id: account.id,
                name: "Mute promo".to_owned(),
                enabled: true,
                priority: 1,
                match_kind: RuleMatchKind::All,
                conditions: vec![RuleCondition {
                    field: ConditionField::From,
                    op: ConditionOp::Contains,
                    value: "ads.example".to_owned(),
                }],
                actions: vec![
                    RuleAction {
                        kind: RuleActionKind::MarkRead,
                        argument: String::new(),
                    },
                    RuleAction {
                        kind: RuleActionKind::SkipNotification,
                        argument: String::new(),
                    },
                ],
                stop_after_match: false,
            })
            .unwrap();

        store
            .persist_notification_intents_for_commit(
                "commit-1",
                &[
                    NewMailNotification {
                        account_id: account.id,
                        message_id: ruled_msg.id,
                        folder_id: inbox.id,
                        sender: "promo@ads.example".to_owned(),
                        subject: "Big sale".to_owned(),
                        action_json: "{}".to_owned(),
                    },
                    NewMailNotification {
                        account_id: account.id,
                        message_id: keep_msg.id,
                        folder_id: inbox.id,
                        sender: "boss@company.example".to_owned(),
                        subject: "Project plan".to_owned(),
                        action_json: "{}".to_owned(),
                    },
                ],
            )
            .unwrap();

        let first = run_pre_notify_triage_and_rules_with_store(&store, &config, &paths, account.id)
            .unwrap();
        assert_eq!(first.applied, 1);

        // OTP 已提取且被规则命中的通知意图已抑制，未命中邮件仍保留 pending。
        let mut envs = store
            .list_unified_inbox_envelopes_filtered(20, 0, None, crate::runtime::now())
            .unwrap();
        envs.sort_by_key(|m| m.id);
        let ruled_env = envs.iter().find(|e| e.id == ruled_msg.id).unwrap();
        assert_eq!(ruled_env.extracted_code.as_deref(), Some("882910"));
        assert!(ruled_env.seen);

        let pending = store.list_pending_notification_intents(20).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].notification.message_id, keep_msg.id);

        // 幂等重跑不重复计数。
        let second =
            run_pre_notify_triage_and_rules_with_store(&store, &config, &paths, account.id)
                .unwrap();
        assert_eq!(second.applied, 0);
    }

    #[test]
    fn undoable_send_queues_with_grace_secs_and_cancels() {
        let store = MailboxStore::open(":memory:").expect("open");
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_home_dir(temp.path());
        let account = Account {
            id: Uuid::new_v4(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        };
        let drafts = Folder {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "Drafts".to_owned(),
            path: "Drafts".to_owned(),
            special_use: Some(SpecialUse::Drafts),
            subscribed: true,
            parent_id: None,
        };
        store.insert_account(&account).unwrap();
        store.insert_folder(&drafts).unwrap();

        let draft = OutboundMessage {
            from: EmailAddress {
                display_name: Some("Me".to_owned()),
                address: account.email.clone(),
            },
            to: vec![EmailAddress {
                display_name: None,
                address: "to@example.com".to_owned(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Undo test".to_owned(),
            text_body: "Body".to_owned(),
            html_body: None,
            attachments: Vec::new(),
            request_read_receipt: false,
            extra_headers: Vec::new(),
        };

        let now = 1_750_000_000_i64;
        assert!(
            crate::message::queue_undoable_send_with_grace(
                &store, &paths, &account, &draft, 0, now, None, None
            )
            .is_err()
        );
        let receipt = crate::message::queue_undoable_send_with_grace(
            &store, &paths, &account, &draft, 10, now, None, None,
        )
        .unwrap();
        let saved = store.scheduled_send(receipt.scheduled_send_id).unwrap();
        assert_eq!(saved.scheduled_at_epoch_secs, now + 10);

        store
            .cancel_scheduled_send(receipt.scheduled_send_id)
            .unwrap();
        assert!(
            store
                .list_due_scheduled_sends(now + 20, 10)
                .unwrap()
                .is_empty()
        );
    }
}
