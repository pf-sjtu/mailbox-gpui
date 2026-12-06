use super::*;
use mailbox_core::AppResult;

/// 发送撰写。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub async fn compose_send(request: ComposeSendRequestDto) -> Result<ComposeSendDto, String> {
    crate::network_policy::require_network_access_str()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    if account.status != AccountStatus::Active {
        return Err(format!("account {} is not active", account.email));
    }
    require_account_send_enabled(&store, &account)?;
    // pin 后的 TempEmail：主撰写器也允许发，但走 cloudflare temp_mail_send，不经 SMTP。
    if account.protocol == ProtocolKind::TempEmail {
        return compose_send_via_temp_mail(account_id, &account, request).await;
    }
    if request.check_intent_only || request.confirm_previous_not_sent {
        return Err(
            "COMPOSE_REQUEST_MODE_INVALID: 发送意图检查与核验恢复仅适用于临时邮箱通道".to_owned(),
        );
    }
    require_smtp_compose_account(&account)?;
    let existing_draft_id = request
        .draft_message_id
        .as_deref()
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let identity = select_compose_identity(&store, account_id, request.identity_id.as_deref())?;
    let apply_signature = request.apply_signature.unwrap_or(true);
    let draft = request.into_outbound_message(&account, &identity)?;
    let fingerprint = compose_request_fingerprint(&draft)?;
    let draft = if apply_signature {
        apply_identity_signature(&store, account_id, &identity, draft)?
    } else {
        draft
    };
    let source_body_ref =
        existing_draft_id.and_then(|id| store.message_body_ref(id).ok().flatten());
    execute_prepared_send(
        store,
        &paths,
        &config,
        &account,
        draft,
        existing_draft_id,
        Uuid::new_v4(),
        &fingerprint,
        source_body_ref.as_deref(),
    )
    .await
}

pub(crate) async fn execute_prepared_send(
    store: MailboxStore,
    paths: &AppPaths,
    config: &AppConfig,
    account: &Account,
    draft: OutboundMessage,
    existing_draft_id: Option<Uuid>,
    attempt_id: Uuid,
    fingerprint: &str,
    source_body_ref: Option<&str>,
) -> Result<ComposeSendDto, String> {
    let account_id = account.id;
    require_app_unlocked()?;
    preflight_compose_send(account, config, &draft)?;
    let rfc822_id = mailbox_backends::generate_rfc822_message_id();
    if let Some(receipt) = reserve_compose_attempt(
        &store,
        paths,
        &draft,
        account_id,
        existing_draft_id,
        attempt_id,
        &rfc822_id,
        fingerprint,
        source_body_ref,
        false,
    )? {
        return Ok(ComposeSendDto {
            message_id: receipt.remote_message_id,
            saved_sent_message_id: None,
            receipt_id: Some(receipt.id.to_string()),
            sent_copy_error: receipt.last_error,
        });
    }
    let outcome = if account.protocol == ProtocolKind::Exchange {
        match ews_send_prepare(&store, account, &draft, Some(&rfc822_id)) {
            Ok(prepared) => ews_send_prepared(prepared)
                .await
                .map_err(|_| "COMPOSE_OUTCOME_UNKNOWN: EWS 未确认发送结果".to_owned()),
            Err(error) => Err(error),
        }
    } else {
        match prepare_direct_smtp(&store, account) {
            Ok((smtp_config, auth, kind)) => {
                let sent_draft = draft.clone();
                crate::platform::spawn_blocking(move || {
                    smtp_send_with_resolved_secret(
                        &smtp_config,
                        &auth,
                        kind,
                        &sent_draft,
                        Some(&rfc822_id),
                    )
                })
                .await
                .unwrap_or_else(|_| Err("COMPOSE_OUTCOME_UNKNOWN: SMTP 发送任务中断".to_owned()))
            }
            Err(error) => Err(error),
        }
    };
    let message_id = match settle_compose_attempt(&store, attempt_id, outcome) {
        Ok(id) => id,
        Err(error) => {
            release_compose_snapshot_if_finished(&store, paths, attempt_id);
            return Err(error);
        }
    };
    if require_app_unlocked().is_err() {
        let _ = store.record_compose_local_repairs(attempt_id, Some("APP_LOCKED"));
        return Ok(ComposeSendDto {
            message_id,
            saved_sent_message_id: None,
            receipt_id: Some(attempt_id.to_string()),
            sent_copy_error: Some("APP_LOCKED: 已发送，暂未处理本地副本和草稿".to_owned()),
        });
    }
    let (saved_sent_message_id, sent_copy_error) = finalize_accepted_compose(
        &store,
        paths,
        config,
        account,
        &draft,
        existing_draft_id,
        attempt_id,
        &message_id,
        source_body_ref,
        true,
    );

    Ok(ComposeSendDto {
        message_id,
        saved_sent_message_id: saved_sent_message_id.map(|id| id.to_string()),
        receipt_id: Some(attempt_id.to_string()),
        sent_copy_error,
    })
}

/// 用户界面确认已展示远端接受回执。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub fn compose_ack_send_receipt(receipt_id: &str) -> Result<(), String> {
    let id = Uuid::parse_str(receipt_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .acknowledge_compose_receipt(id)
        .map_err(|error| error.to_string())
}

/// 列出撰写发件队列。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回结构化业务错误。
pub async fn compose_outbox_list(
    account_id: Uuid,
) -> AppResult<Vec<mailbox_storage::ComposeOutboxEntry>> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    crate::database::service()?
        .read(move |store| store.compose_outbox_entries(account_id))
        .await
}

/// 重新安排撰写发件队列。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回结构化业务错误。
pub async fn compose_outbox_reschedule(
    account_id: Uuid,
    entry_id: Uuid,
    next_epoch: i64,
) -> AppResult<()> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    crate::database::service()?
        .write(move |store| store.reschedule_pending_send(account_id, entry_id, next_epoch))
        .await?;
    crate::outbox_worker::wake_scheduled_worker();
    Ok(())
}

/// 已取消发件队列草稿数据。
#[derive(Serialize)]
pub struct CancelledOutboxDraftDto {
    /// 草稿邮件标识。
    pub draft_message_id: Uuid,
    /// 主题。
    pub subject: String,
    /// 正文。
    pub body: String,
    /// 收件人。
    pub to: Vec<EmailAddress>,
    /// 抄送。
    pub cc: Vec<EmailAddress>,
    /// 密送。
    pub bcc: Vec<EmailAddress>,
    /// 是否请求已读回执。
    pub request_read_receipt: bool,
    /// `attachments`。
    pub attachments: Vec<CancelledOutboxAttachmentDto>,
}

/// 已取消发件队列附件数据。
#[derive(Serialize)]
pub struct CancelledOutboxAttachmentDto {
    /// 文件名。
    pub filename: String,
    /// MIME类型。
    pub mime_type: String,
    /// 大小。
    pub size: usize,
    /// 载荷。
    #[serde(flatten)]
    pub payload: RestoredAttachmentPayload,
}

/// 从草稿恢复的附件内容或暂存标识。
#[derive(Serialize)]
#[serde(untagged)]
pub enum RestoredAttachmentPayload {
    /// 已恢复至进程内附件暂存。
    Staged {
        /// 附件暂存标识。
        staged_id: Uuid,
    },
    /// 兼容以 Base64 形式恢复的附件。
    Legacy {
        /// Base64 编码的附件内容。
        content_base64: String,
    },
}

impl CancelledOutboxDraftDto {
    pub(super) fn from_outbound(
        draft_message_id: Uuid,
        draft: OutboundMessage,
        stage_attachments: bool,
    ) -> AppResult<Self> {
        let attachments = if stage_attachments {
            let (metadata, contents): (Vec<_>, Vec<_>) = draft
                .attachments
                .into_iter()
                .map(|attachment| {
                    (
                        (
                            attachment.filename,
                            attachment.mime_type,
                            attachment.content.len(),
                        ),
                        attachment.content,
                    )
                })
                .unzip();
            let handles = compose_attachment::stage_restored(contents)?;
            metadata
                .into_iter()
                .zip(handles)
                .map(
                    |((filename, mime_type, size), staged_id)| CancelledOutboxAttachmentDto {
                        filename,
                        mime_type,
                        size,
                        payload: RestoredAttachmentPayload::Staged { staged_id },
                    },
                )
                .collect()
        } else {
            draft
                .attachments
                .into_iter()
                .map(|attachment| CancelledOutboxAttachmentDto {
                    filename: attachment.filename,
                    mime_type: attachment.mime_type,
                    size: attachment.content.len(),
                    payload: RestoredAttachmentPayload::Legacy {
                        content_base64: base64::Engine::encode(
                            &BASE64_STANDARD,
                            attachment.content,
                        ),
                    },
                })
                .collect()
        };
        Ok(Self {
            draft_message_id,
            subject: draft.subject,
            body: draft.text_body,
            to: draft.to,
            cc: draft.cc,
            bcc: draft.bcc,
            request_read_receipt: draft.request_read_receipt,
            attachments,
        })
    }

    pub(super) fn release_staged(&self) {
        compose_attachment::release_restored(self.attachments.iter().filter_map(|attachment| {
            match attachment.payload {
                RestoredAttachmentPayload::Staged { staged_id } => Some(staged_id),
                RestoredAttachmentPayload::Legacy { .. } => None,
            }
        }));
    }
}

/// 从取消的发件队列记录读取草稿。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub async fn compose_outbox_cancelled_draft(
    account_id: Uuid,
    entry_id: Uuid,
    stage_attachments: Option<bool>,
) -> Result<CancelledOutboxDraftDto, String> {
    let result = crate::platform::spawn_blocking(move || {
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let store = open_mailbox_store_for_command(&paths)?;
        let task = store
            .scheduled_send(entry_id)
            .map_err(|error| error.to_string())?;
        if task.account_id != account_id
            || task.status != ScheduledSendStatus::Cancelled
            || store
                .draft_edit_is_blocked(task.draft_message_id)
                .map_err(|error| error.to_string())?
        {
            return Err("OUTBOX_DRAFT_UNAVAILABLE: 此排程草稿当前不可编辑".to_owned());
        }
        let draft = rebuild_outbound_from_draft(&store, &paths, task.draft_message_id)?;
        require_app_unlocked()?;
        CancelledOutboxDraftDto::from_outbound(
            task.draft_message_id,
            draft,
            stage_attachments.unwrap_or(false),
        )
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())??;
    if let Err(error) = require_app_unlocked() {
        result.release_staged();
        return Err(error);
    }
    Ok(result)
}

/// 撰写核验判定。
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposeVerificationDecision {
    /// 发送已接受。
    SendAccepted,
    /// 发送未已提交。
    SendNotSubmitted,
    /// `writeback``applied`。
    WritebackApplied,
    /// `writeback``stop`。
    WritebackStop,
}

/// 处理撰写发件队列。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回结构化业务错误。
pub async fn compose_outbox_resolve(
    account_id: Uuid,
    entry_id: Uuid,
    decision: ComposeVerificationDecision,
) -> AppResult<()> {
    require_app_unlocked().map_err(|reason| AppError::validation("APP_LOCKED", reason))?;
    crate::database::service()?
        .write(move |store| match decision {
            ComposeVerificationDecision::SendAccepted => {
                store.resolve_compose_attempt_manually(entry_id, account_id, true)
            }
            ComposeVerificationDecision::SendNotSubmitted => {
                store.resolve_compose_attempt_manually(entry_id, account_id, false)
            }
            ComposeVerificationDecision::WritebackApplied => {
                store.resolve_outbox_writeback_manually(entry_id, account_id, true)
            }
            ComposeVerificationDecision::WritebackStop => {
                store.resolve_outbox_writeback_manually(entry_id, account_id, false)
            }
        })
        .await?;
    if matches!(decision, ComposeVerificationDecision::SendNotSubmitted) {
        // 引用清理失败时由 GC 续跑，人工核验已经提交。
        let _ = crate::database::service()?
            .write(move |store| {
                store
                    .release_compose_recovery_snapshot(entry_id)
                    .map(|_| ())
            })
            .await;
    }
    crate::outbox_worker::wake_outbox_worker();
    crate::outbox_worker::wake_scheduled_worker();
    Ok(())
}

/// 撰写保存草稿。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub fn compose_save_draft(request: ComposeSendRequestDto) -> Result<ComposeSaveDraftDto, String> {
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    require_smtp_compose_account(&account)?;
    let existing_draft_id = request
        .draft_message_id
        .as_deref()
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let identity = select_compose_identity(&store, account_id, request.identity_id.as_deref())?;
    let mut compose_edit = request.compose_edit.clone();
    if let Some(edit) = &mut compose_edit {
        edit.identity_id = Some(identity.id);
    }
    let apply_signature = request.apply_signature.unwrap_or(true);
    let draft = request.into_outbound_message(&account, &identity)?;
    let draft = if apply_signature {
        apply_identity_signature(&store, account_id, &identity, draft)?
    } else {
        draft
    };
    let receipt = save_draft_copy_and_queue_sync(
        &store,
        &paths,
        &account,
        &draft,
        existing_draft_id,
        compose_edit.as_ref(),
    )?;

    Ok(ComposeSaveDraftDto {
        draft_message_id: receipt.draft_message_id.to_string(),
        queued_sync_operation_id: receipt.queued_sync_operation_id.map(|id| id.to_string()),
    })
}

/// 撰写计划。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub fn compose_schedule(request: ComposeScheduleRequestDto) -> Result<ComposeScheduleDto, String> {
    let account_id =
        Uuid::parse_str(&request.draft.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    require_smtp_compose_account(&account)?;
    require_account_send_enabled(&store, &account)?;
    // 与 compose_send 一致严格加载配置：损坏的 settings 不得静默放行只读策略。
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let identity =
        select_compose_identity(&store, account_id, request.draft.identity_id.as_deref())?;
    let compose_edit = request.draft.compose_edit.clone();
    let source_draft_id = request
        .draft
        .draft_message_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let apply_signature = request.draft.apply_signature.unwrap_or(true);
    let draft = request.draft.into_outbound_message(&account, &identity)?;
    let draft = if apply_signature {
        apply_identity_signature(&store, account_id, &identity, draft)?
    } else {
        draft
    };
    preflight_compose_send(&account, &config, &draft)?;
    let receipt = schedule_draft_send(
        &store,
        &paths,
        &account,
        &draft,
        request.scheduled_at_epoch_secs,
        current_epoch_secs().map_err(|error| error.to_string())?,
        compose_edit.as_ref(),
        source_draft_id,
    )
    .map_err(|error| error.to_string())?;

    Ok(ComposeScheduleDto {
        scheduled_send_id: receipt.scheduled_send_id.to_string(),
        draft_message_id: receipt.draft_message_id.to_string(),
    })
}

/// 只读列出账户的定时发送任务（诊断/状态展示用），含持久化的 `last_error`。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn compose_list_scheduled(
    request: ComposeListScheduledRequestDto,
) -> Result<Vec<ComposeScheduledSendDto>, String> {
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let sends = store
        .list_scheduled_sends(account_id)
        .map_err(|error| error.to_string())?;
    Ok(sends
        .into_iter()
        .map(|send| ComposeScheduledSendDto {
            scheduled_send_id: send.id.to_string(),
            draft_message_id: send.draft_message_id.to_string(),
            scheduled_at_epoch_secs: send.scheduled_at_epoch_secs,
            status: send.status.as_str().to_owned(),
            last_error: send.last_error,
            remote_message_id: send.remote_message_id,
        })
        .collect())
}

/// 撰写取消定时。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub fn compose_cancel_scheduled(
    request: ComposeCancelScheduledRequestDto,
) -> Result<ComposeCancelScheduledDto, String> {
    let scheduled_send_id_raw = request.scheduled_send_id;
    let scheduled_send_id =
        Uuid::parse_str(&scheduled_send_id_raw).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .cancel_scheduled_send(scheduled_send_id)
        .map_err(|error| error.to_string())?;
    Ok(ComposeCancelScheduledDto {
        scheduled_send_id: scheduled_send_id.to_string(),
        status: "cancelled".to_owned(),
    })
}

/// 预览按单个收件人拆分的批量发送计划。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
pub fn compose_bulk_single_plan(
    request: ComposeBulkSinglePlanRequestDto,
) -> Result<ComposeBulkSinglePlanDto, String> {
    let account_id =
        Uuid::parse_str(&request.draft.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    let identity =
        select_compose_identity(&store, account_id, request.draft.identity_id.as_deref())?;
    let apply_signature = request.draft.apply_signature.unwrap_or(true);
    let draft = request.draft.into_outbound_message(&account, &identity)?;
    let draft = if apply_signature {
        apply_identity_signature(&store, account_id, &identity, draft)?
    } else {
        draft
    };
    let drafts = expand_bulk_single_recipient(&draft)
        .into_iter()
        .map(ComposeBulkSingleDraftDto::from_outbound)
        .collect();
    Ok(ComposeBulkSinglePlanDto { drafts })
}
