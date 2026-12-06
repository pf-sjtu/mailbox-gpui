use super::*;

/// 规则应用收件箱近期请求参数。
#[derive(Debug, Deserialize)]
pub struct RulesApplyInboxRecentRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 上限。
    pub limit: Option<u32>,
}

/// 规则应用收件箱近期数据。
#[derive(Debug, Serialize)]
pub struct RulesApplyInboxRecentDto {
    /// `applied`。
    pub applied: u32,
}

#[derive(Debug)]
pub(crate) struct InboxRecentApplyOutcome {
    pub(crate) applied: u32,
    pub(crate) applied_message_ids: std::collections::HashSet<Uuid>,
    pub(crate) pending_forwards: Vec<(Uuid, String)>,
}

/// 对账户收件箱邮件执行本地规则动作（同步后 / 保存规则后调用）。
///
/// 只处理仍在 Inbox 的邮件；`move_to_folder` 的 argument 可为文件夹 UUID、path 或 name。
/// `forward` 先入待发送列表，命令返回前经 SMTP/`rule_forward_send` 发出。
/// 默认扫描 500 封、上限 2000，便于对存量 Inbox 生效。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub async fn rules_apply_inbox_recent(
    request: RulesApplyInboxRecentRequestDto,
) -> Result<RulesApplyInboxRecentDto, String> {
    apply_inbox_recent(request, None).await
}

/// 对当前账户的近期收件应用指定启用规则。
///
/// # Errors
///
/// 规则不属于此账户、已停用，或规则执行失败。
pub async fn rule_apply_inbox_recent(
    request: RulesApplyInboxRecentRequestDto,
    rule_id: &str,
) -> Result<RulesApplyInboxRecentDto, String> {
    let rule = Uuid::parse_str(rule_id).map_err(|error| error.to_string())?;
    apply_inbox_recent(request, Some(rule)).await
}

async fn apply_inbox_recent(
    request: RulesApplyInboxRecentRequestDto,
    rule: Option<Uuid>,
) -> Result<RulesApplyInboxRecentDto, String> {
    let RulesApplyInboxRecentRequestDto { account_id, limit } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let limit = limit.unwrap_or(500).clamp(1, 2000);
    let outcome = {
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let store = open_mailbox_store_for_command(&paths)?;
        let config = AppConfig::load_default().map_err(|error| error.to_string())?;
        apply_inbox_recent_scoped(&store, &config, &paths, account_id, limit, rule)?
    };
    let mut applied = outcome.applied;
    let mut counted = outcome.applied_message_ids;
    let mut forward_errors = Vec::new();
    for (message_id, target) in &outcome.pending_forwards {
        match send_rule_forward(account_id, *message_id, target, None).await {
            Ok(result) if result.sent => {
                if let Ok(paths) = AppPaths::default_paths()
                    && let Ok(store) = open_mailbox_store_for_command(&paths)
                {
                    let _ = store.record_rule_action(
                        *message_id,
                        mailbox_core::RuleActionKind::Forward.as_str(),
                        &mailbox_core::normalize_email(target),
                    );
                }
                if counted.insert(*message_id) {
                    applied = applied.saturating_add(1);
                }
            }
            Ok(_) => {}
            Err(error) => forward_errors.push(error),
        }
    }
    if !forward_errors.is_empty() {
        return Err(format!("规则转发失败：{}", forward_errors.join("；")));
    }
    Ok(RulesApplyInboxRecentDto { applied })
}

pub(crate) fn apply_inbox_recent_with_store(
    store: &MailboxStore,
    config: &AppConfig,
    paths: &AppPaths,
    account_id: Uuid,
    limit: u32,
) -> Result<InboxRecentApplyOutcome, String> {
    apply_inbox_recent_scoped(store, config, paths, account_id, limit, None)
}

fn apply_inbox_recent_scoped(
    store: &MailboxStore,
    config: &AppConfig,
    paths: &AppPaths,
    account_id: Uuid,
    limit: u32,
    rule_id: Option<Uuid>,
) -> Result<InboxRecentApplyOutcome, String> {
    let mut rules = store
        .list_mail_rules(account_id)
        .map_err(|error| error.to_string())?;
    if let Some(rule_id) = rule_id {
        rules.retain(|rule| rule.id == rule_id && rule.enabled);
        if rules.is_empty() {
            return Err("RULE_MISSING_OR_DISABLED".into());
        }
    }
    if rules.is_empty() || rules.iter().all(|rule| !rule.enabled) {
        return Ok(InboxRecentApplyOutcome {
            applied: 0,
            applied_message_ids: std::collections::HashSet::new(),
            pending_forwards: Vec::new(),
        });
    }
    let folders = store
        .list_folders(account_id)
        .map_err(|error| error.to_string())?;
    let inbox = folders
        .iter()
        .find(|folder| folder.special_use == Some(mailbox_core::SpecialUse::Inbox))
        .ok_or_else(|| "inbox folder not found".to_owned())?;
    let messages = store
        .list_message_envelopes_by_folder(inbox.id, limit, 0)
        .map_err(|error| error.to_string())?;
    let mut applied = 0u32;
    let mut applied_message_ids = std::collections::HashSet::new();
    let mut pending_forwards = Vec::new();
    let blobs = BlobStore::open_app_blobs(paths).ok();
    let mut resolve = crate::BatchResolveCache::default();
    for message in messages {
        // 已被移走的跳过
        if message.folder_id != inbox.id {
            continue;
        }
        let (ctx, headers_available) = message_match_context(store, blobs.as_ref(), &message);
        let actions = mailbox_core::apply_rules_with_headers(&rules, &ctx, headers_available);
        if actions.is_empty() {
            continue;
        }
        let mut did = false;
        let mut already_forwarded = Vec::new();
        for action in actions {
            let argument = if action.kind == mailbox_core::RuleActionKind::Forward {
                mailbox_core::normalize_email(action.argument.trim())
            } else {
                action.argument.clone()
            };
            if store
                .rule_action_already_applied(message.id, action.kind.as_str(), &argument)
                .unwrap_or(false)
            {
                continue;
            }
            match action.kind {
                mailbox_core::RuleActionKind::MoveToFolder => {
                    let target = resolve_folder_id(&folders, &argument);
                    if let Some(target_folder_id) = target
                        && target_folder_id != message.folder_id
                        && crate::execute_message_batch_item(
                            store,
                            config,
                            &mut resolve,
                            message.id,
                            &MessageBatchActionDto::Move {
                                target_folder_id: target_folder_id.to_string(),
                            },
                        )
                        .is_ok()
                    {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::MarkRead => {
                    // 标已读走 execute_message_batch（内部经 apply_seen_batch 处理，不走逐项执行）
                    let batch = crate::execute_message_batch(
                        store,
                        config,
                        MessageBatchRequestDto {
                            message_ids: vec![message.id.to_string()],
                            action: MessageBatchActionDto::MarkRead,
                            batch_limit: None,
                        },
                    );
                    if matches!(
                        batch,
                        Ok(ref outcome) if outcome.success_count == 1 && outcome.failure_count == 0
                    ) {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::Flag => {
                    if flag_message_and_enqueue(store, config, message.id).is_ok() {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::CopyToFolder => {
                    let target = resolve_folder_id(&folders, &argument);
                    if let Some(target_folder_id) = target
                        && target_folder_id != message.folder_id
                        && crate::execute_message_copy(store, config, message.id, target_folder_id)
                            .is_ok()
                    {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::AddLabel => {
                    if !argument.trim().is_empty()
                        && crate::execute_message_batch_item(
                            store,
                            config,
                            &mut resolve,
                            message.id,
                            &MessageBatchActionDto::AddLabels {
                                labels: vec![argument.trim().to_owned()],
                            },
                        )
                        .is_ok()
                    {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::MarkJunk => {
                    if crate::execute_message_batch_item(
                        store,
                        config,
                        &mut resolve,
                        message.id,
                        &MessageBatchActionDto::MarkJunk,
                    )
                    .is_ok()
                    {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::Delete => {
                    if crate::execute_message_batch_item(
                        store,
                        config,
                        &mut resolve,
                        message.id,
                        &MessageBatchActionDto::Delete,
                    )
                    .is_ok()
                    {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::SetCategory => {
                    if let Some(bucket) = mailbox_core::CategoryBucket::parse(&argument)
                        && store
                            .merge_message_classification(
                                message.id,
                                bucket,
                                None,
                                None,
                                mailbox_core::CategorySource::L0,
                                true,
                            )
                            .is_ok()
                    {
                        let _ =
                            store.record_rule_action(message.id, action.kind.as_str(), &argument);
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::SkipNotification => {
                    if store
                        .record_rule_action(message.id, action.kind.as_str(), &argument)
                        .is_ok()
                    {
                        did = true;
                    }
                }
                mailbox_core::RuleActionKind::Stop => {}
                mailbox_core::RuleActionKind::Forward => {
                    if argument.is_empty() || ctx.headers.is_empty() {
                        continue;
                    }
                    let Ok(account) = account_for_message(store, message.id) else {
                        continue;
                    };
                    if account_allows_server_write_operations(&account, config).is_err() {
                        continue;
                    }
                    let decision = mailbox_core::evaluate_forward(
                        &ctx,
                        &argument,
                        mailbox_core::DEFAULT_MAX_FORWARD_HOPS,
                        &already_forwarded,
                    );
                    if decision == mailbox_core::ForwardDecision::Allow {
                        already_forwarded.push(argument.clone());
                        pending_forwards.push((message.id, argument));
                    }
                }
            }
        }
        if did {
            applied = applied.saturating_add(1);
            applied_message_ids.insert(message.id);
        }
    }
    Ok(InboxRecentApplyOutcome {
        applied,
        applied_message_ids,
        pending_forwards,
    })
}

pub(crate) fn message_match_context(
    store: &MailboxStore,
    blobs: Option<&BlobStore>,
    message: &mailbox_core::MessageEnvelope,
) -> (mailbox_core::MessageMatchContext, bool) {
    let headers = rule_match_headers(store, blobs, message.id);
    let headers_available = headers.is_some();
    let headers = headers.unwrap_or_default();
    let context = mailbox_core::MessageMatchContext {
        from: message.from.address.clone(),
        to: mailbox_core::addresses_from_rfc822_header(&headers, "to"),
        cc: mailbox_core::addresses_from_rfc822_header(&headers, "cc"),
        subject: message.subject.clone(),
        headers,
        has_attachment: message.has_attachment,
    };
    (context, headers_available)
}

fn rule_match_headers(
    store: &MailboxStore,
    blobs: Option<&BlobStore>,
    message_id: Uuid,
) -> Option<Vec<(String, String)>> {
    let blobs = blobs?;
    let (body_ref, partial) = store.message_body_ref_state(message_id).ok().flatten()?;
    if partial {
        return None;
    }
    let bytes = blobs.read_limited(&body_ref, 64 * 1024).ok()?;
    if bytes.first() == Some(&b'{')
        || (!bytes.windows(4).any(|part| part == b"\r\n\r\n")
            && !bytes.windows(2).any(|part| part == b"\n\n"))
    {
        return None;
    }
    let headers = mailbox_core::parse_rfc822_headers(&String::from_utf8_lossy(&bytes));
    (!headers.is_empty()).then_some(headers)
}

pub(crate) fn flag_message_and_enqueue(
    store: &MailboxStore,
    config: &AppConfig,
    message_id: Uuid,
) -> Result<(), String> {
    let account = account_for_message(store, message_id)?;
    // 本地 flag 与 outbox 意图同一事务提交：失败整体回滚，不留半提交窗口。
    let operation = if should_enqueue_message_server_ops(&account, config) {
        Some(build_message_operation(
            account.id,
            OutboxOperationKind::SetFlags,
            &serde_json::json!({
                "message_id": message_id,
                "flagged": true,
            }),
        )?)
    } else {
        None
    };
    let operations: &[OutboxOperation] = operation.as_slice();
    store
        .update_message_state_with_outbox(
            message_id,
            None,
            None,
            Some(true),
            None,
            None,
            operations,
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn resolve_folder_id(folders: &[mailbox_core::Folder], argument: &str) -> Option<Uuid> {
    let argument = argument.trim();
    if argument.is_empty() {
        return None;
    }
    if let Ok(id) = Uuid::parse_str(argument) {
        return folders.iter().find(|folder| folder.id == id).map(|f| f.id);
    }
    folders
        .iter()
        .find(|folder| {
            folder.path.eq_ignore_ascii_case(argument) || folder.name.eq_ignore_ascii_case(argument)
        })
        .map(|folder| folder.id)
}
