use super::*;

/// 列出某账户的自动转发目标。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn forward_target_list(
    request: ForwardTargetListRequestDto,
) -> Result<Vec<ForwardTargetDto>, String> {
    let ForwardTargetListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .list_forward_targets(account_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(ForwardTargetDto::from_target)
        .collect())
}

/// 新建/更新一个自动转发目标及其验证状态。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn forward_target_upsert(
    request: ForwardTargetUpsertRequestDto,
) -> Result<ForwardTargetDto, String> {
    let ForwardTargetUpsertRequestDto {
        id,
        account_id,
        address,
        status,
        keep_copy,
    } = request;
    let id = id
        .map(|raw| Uuid::parse_str(&raw))
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_else(Uuid::new_v4);
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let status = mailbox_core::ForwardStatus::parse(&status)
        .ok_or_else(|| format!("invalid forward status: {status}"))?;
    let address = mailbox_core::normalize_email(&address);
    if address.is_empty() {
        return Err("forward address must not be empty".to_owned());
    }
    let target = mailbox_core::ForwardTarget {
        id,
        account_id,
        address,
        status,
        keep_copy,
    };
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_forward_target(&target)
        .map_err(|error| error.to_string())?;
    Ok(ForwardTargetDto::from_target(target))
}

/// 删除一个自动转发目标。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn forward_target_delete(request: ForwardTargetDeleteRequestDto) -> Result<bool, String> {
    let ForwardTargetDeleteRequestDto { id } = request;
    let id = Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .delete_forward_target(id)
        .map_err(|error| error.to_string())
}

/// 判断 vacation 是否应回复某收件人（系统邮件跳过 + 去重窗口）。返回是否应回复。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn vacation_check(request: VacationCheckRequestDto) -> Result<bool, String> {
    let VacationCheckRequestDto {
        account_id,
        recipient,
        active,
        now_epoch_secs,
        dedup_window_secs,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let window = dedup_window_secs.unwrap_or(86_400);
    if !active {
        return Ok(false);
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .vacation_should_reply_and_record(account_id, &recipient, now_epoch_secs, window)
        .map_err(|error| error.to_string())
}

/// 自动转发：评估防环（标记头跳数/系统邮件/去重）后经 SMTP 重投递到目标地址。
///
/// # Errors
///
/// 验证请求或执行对应的本地及远端操作失败时返回错误字符串。
pub async fn rule_forward_send(request: RuleForwardSendRequestDto) -> Result<RelaySendDto, String> {
    let RuleForwardSendRequestDto {
        account_id,
        message_id,
        target,
        max_hops,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    send_rule_forward(account_id, message_id, &target, max_hops).await
}

pub(crate) async fn send_rule_forward(
    account_id: Uuid,
    message_id: Uuid,
    target: &str,
    max_hops: Option<u32>,
) -> Result<RelaySendDto, String> {
    let (envelope, body, from_identity) = load_relay_source(account_id, message_id)?;
    let headers = relay_headers(&body);
    let ctx = mailbox_core::MessageMatchContext {
        from: envelope.from.address.clone(),
        to: mailbox_core::addresses_from_rfc822_header(&headers, "to"),
        cc: mailbox_core::addresses_from_rfc822_header(&headers, "cc"),
        subject: envelope.subject.clone(),
        headers,
        has_attachment: envelope.has_attachment,
    };
    let decision = mailbox_core::evaluate_forward(
        &ctx,
        target,
        max_hops.unwrap_or(mailbox_core::DEFAULT_MAX_FORWARD_HOPS),
        &[],
    );
    if decision != mailbox_core::ForwardDecision::Allow {
        return Ok(RelaySendDto {
            sent: false,
            reason: format!("{decision:?}"),
        });
    }
    let draft = mailbox_backends::build_forward_message(
        from_identity,
        mailbox_core::EmailAddress {
            display_name: None,
            address: mailbox_core::normalize_email(target),
        },
        &envelope.subject,
        &body,
    );
    let normalized_target = mailbox_core::normalize_email(target);
    if !send_relay_once(
        account_id,
        message_id,
        envelope.rfc_message_id.as_deref(),
        "forward",
        &normalized_target,
        draft,
    )
    .await?
    {
        return Ok(RelaySendDto {
            sent: false,
            reason: "AlreadyForwarded".to_owned(),
        });
    }
    if let Ok(paths) = AppPaths::default_paths()
        && let Ok(store) = open_mailbox_store_for_command(&paths)
    {
        let _ = store.record_rule_action(
            message_id,
            mailbox_core::RuleActionKind::Forward.as_str(),
            &normalized_target,
        );
    }
    Ok(RelaySendDto {
        sent: true,
        reason: "forwarded".to_owned(),
    })
}

/// vacation 自动回复：系统邮件跳过 + 去重窗口判定后经 SMTP 回发给原发件人。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub async fn vacation_reply_send(
    request: VacationReplySendRequestDto,
) -> Result<RelaySendDto, String> {
    let VacationReplySendRequestDto {
        account_id,
        message_id,
        vacation_body,
        active,
        now_epoch_secs,
        dedup_window_secs,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let (envelope, body, from_identity) = load_relay_source(account_id, message_id)?;
    let ctx = mailbox_core::MessageMatchContext {
        from: envelope.from.address.clone(),
        subject: envelope.subject.clone(),
        headers: relay_headers(&body),
        ..Default::default()
    };
    let decision = mailbox_core::evaluate_vacation(&ctx, active, false);
    if decision != mailbox_core::VacationDecision::Reply {
        return Ok(RelaySendDto {
            sent: false,
            reason: format!("{decision:?}"),
        });
    }
    // 去重窗口原子判定并记录。
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let should = store
        .vacation_should_reply_and_record(
            account_id,
            &envelope.from.address,
            now_epoch_secs,
            dedup_window_secs.unwrap_or(86_400),
        )
        .map_err(|error| error.to_string())?;
    if !should {
        return Ok(RelaySendDto {
            sent: false,
            reason: "AlreadyReplied".to_owned(),
        });
    }
    let draft = mailbox_backends::build_vacation_reply(
        from_identity,
        envelope.from.clone(),
        &envelope.subject,
        &vacation_body,
    );
    let recipient = mailbox_core::normalize_email(&envelope.from.address);
    if !send_relay_once(
        account_id,
        message_id,
        envelope.rfc_message_id.as_deref(),
        "vacation",
        &recipient,
        draft,
    )
    .await?
    {
        return Ok(RelaySendDto {
            sent: false,
            reason: "AlreadyReplied".to_owned(),
        });
    }
    Ok(RelaySendDto {
        sent: true,
        reason: "replied".to_owned(),
    })
}

fn relay_headers(body: &str) -> Vec<(String, String)> {
    if body.trim_start().starts_with('{') {
        Vec::new()
    } else {
        mailbox_core::parse_rfc822_headers(body)
    }
}

async fn send_relay_once(
    account_id: Uuid,
    source_message_id: Uuid,
    source_rfc_message_id: Option<&str>,
    action: &str,
    target: &str,
    draft: mailbox_backends::OutboundMessage,
) -> Result<bool, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    if action == "forward"
        && store
            .rule_action_already_applied(source_message_id, action, target)
            .map_err(|error| error.to_string())?
    {
        return Ok(false);
    }
    let attempt_id = Uuid::new_v4();
    let message_id = mailbox_backends::generate_rfc822_message_id();
    let source_key = source_rfc_message_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map_or_else(|| source_message_id.to_string(), |id| format!("rfc:{id}"));
    let fingerprint = format!("rule:{action}:{}:{source_key}:{target}", source_key.len());
    if store
        .begin_recoverable_compose_attempt(
            attempt_id,
            account_id,
            None,
            &message_id,
            &fingerprint,
            None,
            None,
            true,
        )
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Ok(false);
    }
    let outcome =
        crate::message::smtp_send_for_account_with_id(account_id, draft, message_id).await;
    crate::message::settle_compose_attempt(&store, attempt_id, outcome)?;
    let _ = store.record_compose_local_repairs(attempt_id, None);
    Ok(true)
}
