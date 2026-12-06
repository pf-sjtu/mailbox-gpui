use super::*;
use mailbox_core::AppResult;

/// `resumed`草稿数据。
#[derive(Serialize)]
pub struct ResumedDraftDto {
    /// 草稿。
    #[serde(flatten)]
    pub draft: CancelledOutboxDraftDto,
    /// 发信身份标识。
    pub identity_id: Option<Uuid>,
    /// HTML 正文。
    pub html_body: Option<String>,
    /// 撰写编辑。
    pub compose_edit: Option<ComposeEditDto>,
    /// 已准备正文。
    pub prepared_body: bool,
}

fn draft_unavailable() -> AppError {
    AppError::validation("COMPOSE_DRAFT_UNAVAILABLE", "本地草稿已不可用于编辑")
}

pub(super) fn load_editable_draft(
    store: &MailboxStore,
    paths: &AppPaths,
    account_id: Uuid,
    draft_message_id: Uuid,
    stage_attachments: bool,
) -> AppResult<ResumedDraftDto> {
    let envelope = store
        .message_envelope(draft_message_id)
        .map_err(|_| draft_unavailable())?;
    let folder = store
        .folder_by_id(envelope.folder_id)
        .map_err(|_| draft_unavailable())?;
    if envelope.account_id != account_id
        || folder.account_id != account_id
        || folder.special_use != Some(SpecialUse::Drafts)
        || store.draft_edit_is_blocked(draft_message_id)?
    {
        return Err(draft_unavailable());
    }
    let (mut draft, compose_edit) = rebuild_outbound_with_editor(store, paths, draft_message_id)
        .map_err(|_| draft_unavailable())?;
    Ok(ResumedDraftDto {
        identity_id: compose_edit.as_ref().and_then(|edit| edit.identity_id),
        compose_edit,
        html_body: draft.html_body.take(),
        prepared_body: store.draft_has_scheduled_snapshot(draft_message_id)?,
        draft: CancelledOutboxDraftDto::from_outbound(draft_message_id, draft, stage_attachments)?,
    })
}

/// 恢复既有草稿的正文和附件暂存句柄。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回结构化业务错误。
pub async fn compose_resume_draft(
    account_id: Uuid,
    draft_message_id: Uuid,
    stage_attachments: Option<bool>,
) -> AppResult<ResumedDraftDto> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    let result = crate::platform::spawn_blocking(move || {
        let paths = AppPaths::default_paths()?;
        let store = MailboxStore::open_app_database_read_only(&paths)?;
        load_editable_draft(
            &store,
            &paths,
            account_id,
            draft_message_id,
            stage_attachments.unwrap_or(false),
        )
    })
    .await
    .map_err(|_| draft_unavailable())??;
    if let Err(reason) = require_app_unlocked() {
        result.draft.release_staged();
        return Err(AppError::validation("APP_LOCKED", reason));
    }
    Ok(result)
}

#[test]
fn resume_uses_saved_editing_snapshot_without_admitting_other_accounts_or_scheduled_drafts() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = crate::tests::account_for_test("sender@example.test");
    let folder = crate::tests::folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let draft = OutboundMessage {
        from: EmailAddress {
            address: account.email.clone(),
            display_name: None,
        },
        to: vec![EmailAddress {
            address: "recipient@example.test".into(),
            display_name: None,
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Draft subject".into(),
        text_body: "editable body\n\n> quote".into(),
        html_body: None,
        attachments: vec![OutboundAttachment {
            filename: "note.txt".into(),
            mime_type: "text/plain".into(),
            content: b"test".to_vec(),
        }],
        request_read_receipt: true,
        extra_headers: Vec::new(),
    };
    let identity_id = Uuid::new_v4();
    let edit = ComposeEditDto {
        version: 1,
        include_quoted_text: true,
        quoted_suffix: "\n\n> quote".into(),
        identity_id: Some(identity_id),
    };
    let id = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, Some(&edit))
        .unwrap()
        .draft_message_id;
    let before = store.list_pending_outbox_operations(10).unwrap().len();
    let restored =
        serde_json::to_value(load_editable_draft(&store, &paths, account.id, id, false).unwrap())
            .unwrap();
    assert_eq!(restored["draft_message_id"], id.to_string());
    assert_eq!(restored["identity_id"], identity_id.to_string());
    assert_eq!(restored["body"], draft.text_body);
    assert_eq!(restored["prepared_body"], false);
    assert_eq!(
        restored["compose_edit"]["quoted_suffix"],
        edit.quoted_suffix
    );
    assert_eq!(restored["to"][0]["address"], "recipient@example.test");
    assert_eq!(restored["request_read_receipt"], true);
    assert_eq!(restored["attachments"][0]["content_base64"], "dGVzdA==");
    let native = load_editable_draft(&store, &paths, account.id, id, true).unwrap();
    let native_json = serde_json::to_value(&native).unwrap();
    let attachment_json = &native_json["attachments"][0];
    assert!(attachment_json.get("content_base64").is_none());
    assert_eq!(attachment_json["size"], 4);
    let attachment: crate::dtos::ComposeAttachmentDto =
        serde_json::from_value(attachment_json.clone()).unwrap();
    let outbound = attachment.into_outbound_attachment().unwrap();
    assert_eq!(outbound.filename, "note.txt");
    assert_eq!(outbound.content, b"test");
    native.draft.release_staged();
    assert_eq!(
        store.list_pending_outbox_operations(10).unwrap().len(),
        before
    );
    assert!(load_editable_draft(&store, &paths, Uuid::new_v4(), id, false).is_err());
    let scheduled = save_draft_snapshot(
        &store,
        &paths,
        &account,
        &draft,
        None,
        None,
        Some((Uuid::new_v4(), 1_900_000_000)),
    )
    .unwrap()
    .draft_message_id;
    assert!(load_editable_draft(&store, &paths, account.id, scheduled, true).is_err());
}

#[test]
fn resume_recovers_failed_schedule_but_blocks_uncertain_send() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = crate::tests::account_for_test("sender@example.test");
    let folder = crate::tests::folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let mut draft = crate::tests::outbound_for_test(&account.email);
    draft.attachments.push(OutboundAttachment {
        filename: "note.txt".into(),
        mime_type: "text/plain".into(),
        content: b"test".to_vec(),
    });
    let config = AppConfig::default();
    let failed =
        schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None).unwrap();
    store
        .update_account_status(account.id, AccountStatus::Disabled)
        .unwrap();
    let sent = dispatch_due_scheduled_sends(&store, &paths, &config, 200, |_, _, _| {
        panic!("account preflight must reject before send")
    })
    .unwrap();
    assert_eq!(sent, 0);
    let failed_row = store.scheduled_send(failed.scheduled_send_id).unwrap();
    assert_eq!(failed_row.status, ScheduledSendStatus::Failed);
    assert!(failed_row.remote_message_id.is_none());
    assert!(failed_row.last_error.unwrap().contains("is not active"));
    let restored = load_editable_draft(&store, &paths, account.id, failed.draft_message_id, false)
        .expect("definitively unsent draft can resume");
    let restored = serde_json::to_value(restored).unwrap();
    assert_eq!(restored["subject"], draft.subject);
    assert_eq!(restored["body"], draft.text_body);
    assert_eq!(restored["prepared_body"], true);
    assert_eq!(restored["attachments"][0]["content_base64"], "dGVzdA==");

    store
        .update_account_status(account.id, AccountStatus::Active)
        .unwrap();
    let uncertain =
        schedule_draft_send(&store, &paths, &account, &draft, 300, 200, None, None).unwrap();
    let sent = dispatch_due_scheduled_sends(&store, &paths, &config, 300, |_, _, _| {
        Err("SMTP_SEND_UNKNOWN".to_owned())
    })
    .unwrap();
    assert_eq!(sent, 0);
    assert_eq!(
        store
            .scheduled_send(uncertain.scheduled_send_id)
            .unwrap()
            .status,
        ScheduledSendStatus::NeedsVerification
    );
    assert!(
        load_editable_draft(
            &store,
            &paths,
            account.id,
            uncertain.draft_message_id,
            false
        )
        .is_err()
    );

    let rejected =
        schedule_draft_send(&store, &paths, &account, &draft, 400, 300, None, None).unwrap();
    let sent = dispatch_due_scheduled_sends(&store, &paths, &config, 400, |_, _, _| {
        Err("SMTP_SEND_FAILED: recipient rejected".to_owned())
    })
    .unwrap();
    assert_eq!(sent, 0);
    assert!(
        load_editable_draft(&store, &paths, account.id, rejected.draft_message_id, false).is_ok()
    );

    let legacy =
        schedule_draft_send(&store, &paths, &account, &draft, 500, 400, None, None).unwrap();
    assert!(
        store
            .claim_scheduled_send(legacy.scheduled_send_id)
            .unwrap()
    );
    store
        .update_scheduled_send_status(
            legacy.scheduled_send_id,
            ScheduledSendStatus::Failed,
            Some("stale claim reclaimed without remote message id"),
        )
        .unwrap();
    assert!(
        load_editable_draft(&store, &paths, account.id, legacy.draft_message_id, false).is_err()
    );
}

#[test]
fn draft_with_unresolved_or_accepted_attempt_cannot_be_resumed_or_rescheduled() {
    use crate::tests::{account_for_test, folder_for_test, outbound_for_test};

    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = account_for_test("source@example.test");
    store.insert_account(&account).unwrap();
    store
        .insert_folder(&folder_for_test(account.id, "Drafts", SpecialUse::Drafts))
        .unwrap();
    let draft = outbound_for_test(&account.email);
    for status in ["sending", "unknown", "accepted"] {
        let draft_id = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
            .unwrap()
            .draft_message_id;
        let body_ref = store.message_body_ref(draft_id).unwrap();
        let attempt_id = Uuid::new_v4();
        store
            .begin_compose_attempt(
                attempt_id,
                account.id,
                Some(draft_id),
                &format!("<{status}@example.test>"),
            )
            .unwrap();
        match status {
            "unknown" => store
                .finish_compose_attempt(attempt_id, None, Some(("SMTP_SEND_UNKNOWN", true)))
                .unwrap(),
            "accepted" => store
                .finish_compose_attempt(attempt_id, Some("<remote@example.test>"), None)
                .unwrap(),
            _ => {}
        }
        assert!(
            load_editable_draft(&store, &paths, account.id, draft_id, false).is_err(),
            "{status}"
        );
        let schedule_id = Uuid::new_v4();
        assert!(
            save_draft_snapshot(
                &store,
                &paths,
                &account,
                &draft,
                Some(draft_id),
                None,
                Some((schedule_id, 200))
            )
            .is_err(),
            "{status}"
        );
        assert!(store.scheduled_send(schedule_id).is_err(), "{status}");
        assert_eq!(store.message_body_ref(draft_id).unwrap(), body_ref);
    }
    let source = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .unwrap()
        .draft_message_id;
    let source_body = store.message_body_ref(source).unwrap();
    let receipt = schedule_draft_send(
        &store,
        &paths,
        &account,
        &draft,
        200,
        100,
        None,
        Some(source),
    )
    .expect("ordinary saved draft can be scheduled");
    assert_ne!(receipt.draft_message_id, source);
    assert_eq!(store.message_body_ref(source).unwrap(), source_body);
}
