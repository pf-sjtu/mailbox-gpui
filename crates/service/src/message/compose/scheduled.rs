use super::*;

/// 扫描并发送到期的定时发送任务。
pub(crate) fn dispatch_due_scheduled_sends<F>(
    store: &MailboxStore,
    paths: &AppPaths,
    config: &AppConfig,
    now_epoch_secs: i64,
    send: F,
) -> Result<u32, String>
where
    F: FnMut(&Account, &OutboundMessage, String) -> Result<String, String>,
{
    dispatch_due_scheduled_sends_with_notification(
        store,
        paths,
        config,
        now_epoch_secs,
        send,
        emit_scheduled_send_failure,
    )
}

fn dispatch_due_scheduled_sends_with_notification(
    store: &MailboxStore,
    paths: &AppPaths,
    config: &AppConfig,
    now_epoch_secs: i64,
    mut send: impl FnMut(&Account, &OutboundMessage, String) -> Result<String, String>,
    mut notify: impl FnMut(&ScheduledSend, ScheduledSendStatus, &str),
) -> Result<u32, String> {
    store
        .quarantine_stale_compose_attempts()
        .map_err(|error| error.to_string())?;
    store
        .recover_stale_scheduled_sends()
        .map_err(|error| error.to_string())?;
    let due = store
        .list_due_scheduled_sends(now_epoch_secs, 20)
        .map_err(|error| error.to_string())?;
    let mut sent_count = 0;
    for scheduled in due {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        let attempt_id = Uuid::new_v4();
        if !store
            .claim_due_scheduled_send_with_attempt(
                scheduled.id,
                scheduled.scheduled_at_epoch_secs,
                now_epoch_secs,
                attempt_id,
            )
            .map_err(|error| error.to_string())?
        {
            continue;
        }
        if crate::app_lock_blocks_background_work() {
            let _ = store.release_claimed_scheduled_send(scheduled.id, attempt_id);
            break;
        }
        // 界面只接收已经持久化的终态。冲突时保留已有状态，并继续本轮派发。
        let mut mark_terminal = |status: ScheduledSendStatus, reason: &str| {
            if let Err(error) = store.update_claimed_scheduled_send_status(
                scheduled.id,
                attempt_id,
                status,
                Some(reason),
            ) {
                eprintln!(
                    "[scheduled-send] status update failed id={} status={status:?}: {error}",
                    scheduled.id
                );
                return;
            }
            notify(&scheduled, status, reason);
        };
        let Some(account) = store
            .list_accounts()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|account| account.id == scheduled.account_id)
        else {
            eprintln!(
                "[scheduled-send] account missing id={} account={}",
                scheduled.id, scheduled.account_id
            );
            mark_terminal(
                ScheduledSendStatus::Failed,
                "scheduled send account no longer exists",
            );
            continue;
        };
        let draft = match rebuild_outbound_from_draft(store, paths, scheduled.draft_message_id) {
            Ok(draft) => draft,
            Err(error) => {
                eprintln!(
                    "[scheduled-send] draft rebuild failed id={} draft={}: {error}",
                    scheduled.id, scheduled.draft_message_id
                );
                mark_terminal(
                    ScheduledSendStatus::Failed,
                    &format!("draft rebuild failed: {error}"),
                );
                continue;
            }
        };
        // 与 compose_send 同一发送前校验：账户停用/策略变化/附件超限都在执行点重新评估。
        if let Err(error) = require_account_send_enabled(store, &account)
            .and_then(|()| preflight_compose_send(&account, config, &draft))
        {
            eprintln!(
                "[scheduled-send] preflight rejected id={}: {error}",
                scheduled.id
            );
            mark_terminal(
                ScheduledSendStatus::Failed,
                &format!("preflight rejected: {error}"),
            );
            continue;
        }
        let message_id = mailbox_backends::generate_rfc822_message_id();
        let source_body_ref = store
            .message_body_ref(scheduled.draft_message_id)
            .map_err(|error| error.to_string())?;
        match reserve_claimed_scheduled_attempt(
            store,
            paths,
            &draft,
            &scheduled,
            attempt_id,
            &message_id,
            source_body_ref.as_deref(),
        ) {
            Ok(None) => {}
            Ok(Some(receipt)) => {
                store
                    .finish_claimed_scheduled_send_accepted(
                        scheduled.id,
                        attempt_id,
                        &receipt.remote_message_id,
                    )
                    .map_err(|error| error.to_string())?;
                continue;
            }
            Err(error) => {
                if error.contains("SCHEDULED_SEND_CLAIM_LOST") {
                    continue;
                }
                if error.contains("COMPOSE_OUTCOME_UNKNOWN") {
                    mark_terminal(ScheduledSendStatus::NeedsVerification, &error);
                    continue;
                }
                // 尚未外发，释放认领供下轮重试。
                store
                    .release_claimed_scheduled_send(scheduled.id, attempt_id)
                    .map_err(|error| error.to_string())?;
                return Err(error);
            }
        }
        if !store
            .claimed_scheduled_attempt_can_send(scheduled.id, attempt_id)
            .map_err(|error| error.to_string())?
        {
            continue;
        }
        let outcome = send(&account, &draft, message_id);
        if let Err(reason) = &outcome
            && matches!(reason.as_str(), "SCHEDULED_ACCOUNT_BUSY" | "APP_LOCKED")
        {
            store
                .finish_compose_attempt(attempt_id, None, Some((reason, false)))
                .map_err(|error| error.to_string())?;
            release_compose_snapshot_if_finished(store, paths, attempt_id);
            store
                .release_claimed_scheduled_send(scheduled.id, attempt_id)
                .map_err(|error| error.to_string())?;
            if reason == "APP_LOCKED" {
                break;
            }
            continue;
        }
        match settle_compose_attempt(store, attempt_id, outcome) {
            Ok(message_id) => {
                let recipients: Vec<EmailAddress> = draft
                    .to
                    .iter()
                    .chain(draft.cc.iter())
                    .chain(draft.bcc.iter())
                    .cloned()
                    .collect();
                let _ = store.record_recipient_history(account.id, &recipients);
                if let Err(error) = store.finish_claimed_scheduled_send_accepted(
                    scheduled.id,
                    attempt_id,
                    &message_id,
                ) {
                    // 独立的发送记录已保存服务端回执。
                    eprintln!(
                        "[scheduled-send] acceptance write failed id={} message={message_id}: {error}",
                        scheduled.id
                    );
                }
                if crate::app_lock_blocks_background_work() {
                    let _ = store.record_compose_local_repairs(attempt_id, Some("APP_LOCKED"));
                } else {
                    let _ = finalize_accepted_compose(
                        store,
                        paths,
                        config,
                        &account,
                        &draft,
                        Some(scheduled.draft_message_id),
                        attempt_id,
                        &message_id,
                        source_body_ref.as_deref(),
                        true,
                    );
                }
                sent_count += 1;
            }
            Err(error) => {
                release_compose_snapshot_if_finished(store, paths, attempt_id);
                let status = if error.contains("COMPOSE_OUTCOME_UNKNOWN") {
                    ScheduledSendStatus::NeedsVerification
                } else {
                    ScheduledSendStatus::Failed
                };
                mark_terminal(status, &error);
            }
        }
    }
    Ok(sent_count)
}

#[cfg(test)]
#[path = "scheduled_test.rs"]
mod tests;

/// 定时发送失败事件：前端监听后 toast；无 app 句柄（单测/诊断 CLI）时静默跳过。
fn emit_scheduled_send_failure(
    scheduled: &ScheduledSend,
    status: ScheduledSendStatus,
    reason: &str,
) {
    let Some(supervisor) = crate::runtime::SUPERVISOR.get() else {
        return;
    };
    supervisor
        .app
        .emit(crate::platform::AppEvent::MailScheduledSend {
            scheduled_send_id: scheduled.id.to_string(),
            draft_message_id: scheduled.draft_message_id.to_string(),
            status: status.as_str().to_owned(),
            last_error: Some(reason.to_owned()),
        });
}

/// 查找账户策略（精确邮箱，再小写匹配）。
#[must_use]
pub(crate) fn account_policy_for<'a>(
    account: &Account,
    config: &'a AppConfig,
) -> Option<&'a mailbox_core::AccountPolicy> {
    config
        .account_policies
        .iter()
        .find_map(|(email, policy)| email.eq_ignore_ascii_case(&account.email).then_some(policy))
}

pub(crate) fn all_recipients_are_self(account: &Account, draft: &OutboundMessage) -> bool {
    let self_address = account.email.to_ascii_lowercase();
    draft
        .to
        .iter()
        .chain(draft.cc.iter())
        .chain(draft.bcc.iter())
        .all(|address| address.address.to_ascii_lowercase() == self_address)
}

/// 可撤回短延迟发送请求（Undo Send）。
#[derive(Debug, Deserialize)]
pub struct ComposeSendUndoableRequestDto {
    /// 草稿。
    #[serde(flatten)]
    pub draft: ComposeSendRequestDto,
    /// 宽限（秒）。
    pub grace_secs: Option<u32>,
}

/// 可撤回短延迟发送回执。
#[derive(Debug, Serialize)]
pub struct ComposeUndoableSendDto {
    /// 定时发送标识。
    pub scheduled_send_id: String,
    /// 草稿邮件标识。
    pub draft_message_id: String,
    /// 计划发送时间（Unix 秒）。
    pub scheduled_at_epoch_secs: i64,
}

/// 以短延迟窗口（默认 8 秒，范围 1..=120 秒）入队 `scheduled_sends` 以便用户在倒计时内撤回。
pub(crate) fn queue_undoable_send_with_grace(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    grace_secs: u32,
    now_epoch_secs: i64,
    compose_edit: Option<&ComposeEditDto>,
    source_draft_id: Option<Uuid>,
) -> Result<ScheduleDraftSendReceipt, mailbox_core::AppError> {
    if !(1..=120).contains(&grace_secs) {
        return Err(mailbox_core::AppError::validation(
            "UNDO_SEND_GRACE_OUT_OF_RANGE",
            "grace_secs must be between 1 and 120 seconds",
        ));
    }
    let scheduled_at = now_epoch_secs.saturating_add(i64::from(grace_secs));
    let receipt = schedule_draft_send(
        store,
        paths,
        account,
        draft,
        scheduled_at,
        now_epoch_secs,
        compose_edit,
        source_draft_id,
    )?;
    let recipients: Vec<EmailAddress> = draft
        .to
        .iter()
        .chain(draft.cc.iter())
        .chain(draft.bcc.iter())
        .cloned()
        .collect();
    let _ = store.record_recipient_history(account.id, &recipients);
    Ok(receipt)
}

/// 带撤回宽限窗口的发信入队命令（与 `compose_cancel_scheduled` 配合实现 Undo Send）。
///
/// # Errors
///
/// 撰写请求、应用锁或草稿及发送状态操作失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn compose_send_with_undo(
    request: ComposeSendUndoableRequestDto,
) -> Result<ComposeUndoableSendDto, String> {
    crate::network_policy::require_network_access_str()?;
    let grace_secs = request.grace_secs.unwrap_or(8);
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
    let now = crate::runtime::now();
    let receipt = queue_undoable_send_with_grace(
        &store,
        &paths,
        &account,
        &draft,
        grace_secs,
        now,
        compose_edit.as_ref(),
        source_draft_id,
    )
    .map_err(|error| error.to_string())?;
    Ok(ComposeUndoableSendDto {
        scheduled_send_id: receipt.scheduled_send_id.to_string(),
        draft_message_id: receipt.draft_message_id.to_string(),
        scheduled_at_epoch_secs: now.saturating_add(i64::from(grace_secs)),
    })
}
