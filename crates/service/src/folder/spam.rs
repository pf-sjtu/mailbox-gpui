use super::*;

/// 列出适用于某账户的发件人黑白名单（账户级 + 全局）。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn sender_filter_list(
    request: SenderFilterListRequestDto,
) -> Result<Vec<SenderFilterDto>, String> {
    let SenderFilterListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .list_sender_filters(account_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(SenderFilterDto::from_filter)
        .collect())
}

/// 新增/更新一条发件人黑白名单规则（pattern 归一化：地址去 +tag、域名去前导点）。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn sender_filter_upsert(
    request: SenderFilterUpsertRequestDto,
) -> Result<SenderFilterDto, String> {
    let SenderFilterUpsertRequestDto {
        id,
        account_id,
        kind,
        scope,
        pattern,
    } = request;
    let id = id
        .map(|raw| Uuid::parse_str(&raw))
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_else(Uuid::new_v4);
    let account_id = account_id
        .map(|raw| Uuid::parse_str(&raw))
        .transpose()
        .map_err(|error| error.to_string())?;
    let kind = mailbox_core::SenderFilterKind::parse(&kind)
        .ok_or_else(|| format!("invalid sender filter kind: {kind}"))?;
    let scope = mailbox_core::SenderFilterScope::parse(&scope)
        .ok_or_else(|| format!("invalid sender filter scope: {scope}"))?;
    let pattern = match scope {
        mailbox_core::SenderFilterScope::Address => mailbox_core::normalize_email(&pattern),
        mailbox_core::SenderFilterScope::Domain => {
            pattern.trim().trim_start_matches('.').to_ascii_lowercase()
        }
    };
    if pattern.is_empty() {
        return Err("sender filter pattern must not be empty".to_owned());
    }
    let filter = mailbox_core::SenderFilter {
        id,
        account_id,
        kind,
        scope,
        pattern,
    };
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_sender_filter(&filter)
        .map_err(|error| error.to_string())?;
    Ok(SenderFilterDto::from_filter(filter))
}

/// 删除一条发件人黑白名单规则。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn sender_filter_delete(request: SenderFilterDeleteRequestDto) -> Result<bool, String> {
    let SenderFilterDeleteRequestDto { id } = request;
    let id = Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .delete_sender_filter(id)
        .map_err(|error| error.to_string())
}

/// 解析服务端反垃圾信号（仅展示，不做本地硬拦截）。
#[must_use]
pub fn mail_spam_signals(request: SpamSignalsRequestDto) -> SpamSignalsDto {
    let SpamSignalsRequestDto { headers } = request;
    let signals = mailbox_core::parse_spam_signals(&headers);
    SpamSignalsDto {
        flagged: signals.flagged,
        score: signals.score,
        spf: signals.spf,
        dkim: signals.dkim,
        dmarc: signals.dmarc,
    }
}

/// 标记为非垃圾：移出 Junk、去 `junk` 标签、`$NotJunk` 信号，并可隐式加白发件人。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn message_mark_not_junk(
    request: MarkNotJunkRequestDto,
) -> Result<MessageOperationDto, String> {
    let MarkNotJunkRequestDto {
        message_id,
        target_folder_id,
        whitelist_sender,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let target_folder_id = Uuid::parse_str(&target_folder_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    execute_message_mark_not_junk(
        &store,
        &config,
        message_id,
        target_folder_id,
        whitelist_sender,
    )
}

pub(crate) fn execute_message_mark_not_junk(
    store: &MailboxStore,
    config: &AppConfig,
    message_id: Uuid,
    target_folder_id: Uuid,
    whitelist_sender: bool,
) -> Result<MessageOperationDto, String> {
    let message = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?;
    let account = store
        .account_by_id(message.account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {}", message.account_id))?;
    account_allows_server_write_operations(&account, config)?;
    let enqueue_server = crate::message::should_enqueue_existing_message_server_ops(
        store, &account, config, message_id,
    )?;
    store
        .move_message_to_folder(message_id, target_folder_id)
        .map_err(|error| error.to_string())?;
    remove_message_labels(store, message_id, &["junk".to_owned()])
        .map_err(|error| error.to_string())?;
    if whitelist_sender {
        let pattern = mailbox_core::normalize_email(&message.from.address);
        if !pattern.is_empty() {
            store
                .upsert_sender_filter(&mailbox_core::SenderFilter {
                    id: Uuid::new_v4(),
                    account_id: Some(message.account_id),
                    kind: mailbox_core::SenderFilterKind::Allow,
                    scope: mailbox_core::SenderFilterScope::Address,
                    pattern,
                })
                .map_err(|error| error.to_string())?;
        }
    }
    let mut queued_sync_operation_id = None;
    // IMAP：先 STORE `$NotJunk`（UID 映射仍指向 Junk），再 MOVE；MOVE 成功后会删映射。
    // Exchange：只 MOVE，不入队 IMAP keyword（EWS 不能假成功吞掉）。
    if enqueue_server && account.protocol == ProtocolKind::ImapSmtp {
        queued_sync_operation_id = Some(enqueue_message_operation(
            store,
            message.account_id,
            OutboxOperationKind::SetFlags,
            &json!({
                "message_id": message_id,
                "remove_labels": ["junk"],
                "add_keywords": ["$NotJunk"],
                "remove_keywords": ["$Junk"],
                "reason": "mark_not_junk"
            }),
        )?);
    }
    if enqueue_server {
        queued_sync_operation_id = Some(enqueue_message_operation(
            store,
            message.account_id,
            OutboxOperationKind::Move,
            &json!({
                "message_id": message_id,
                "target_folder_id": target_folder_id,
                "reason": "mark_not_junk"
            }),
        )?);
    }
    Ok(MessageOperationDto {
        message_id: message_id.to_string(),
        queued_sync_operation_id: queued_sync_operation_id.map(|id| id.to_string()),
    })
}

/// 过期 Junk/Trash 清理：有远端映射先入队 `Delete`，再删本地行。
/// 只读 IMAP/Exchange 不删本地，避免下次同步把服务端邮件拉回来。
pub(crate) fn purge_aged_special_use_messages(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    config: &AppConfig,
    special_use: &str,
    retention_days: u32,
) -> Result<usize, String> {
    let enqueue_server = should_enqueue_message_server_ops(account, config);
    if protocol_enqueues_message_server_ops(account.protocol) && !enqueue_server {
        return Ok(0);
    }
    let aged = store
        .list_special_use_messages_older_than(account.id, special_use, retention_days)
        .map_err(|error| error.to_string())?;
    let mut deleted = 0usize;
    let mut orphans = Vec::new();
    for item in aged {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        if enqueue_server {
            match enqueue_remote_delete_if_mapped(store, account, config, item.message_id) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    // MOVE 后 UID 映射尚未重建：只删本地会让服务端 junk 永不过期/同步再拉回。
                    continue;
                }
                Err(error) => {
                    eprintln!(
                        "[maintenance] enqueue remote delete failed message={}: {error}",
                        item.message_id
                    );
                    continue;
                }
            }
        }
        match store.delete_message_collect_orphaned_blobs(item.message_id) {
            Ok(refs) => {
                deleted = deleted.saturating_add(1);
                orphans.extend(refs);
            }
            Err(error) => {
                eprintln!(
                    "[maintenance] delete aged message failed message={}: {error}",
                    item.message_id
                );
            }
        }
    }
    if !orphans.is_empty()
        && let Ok(blobs) = BlobStore::open_app_blobs(paths)
    {
        let _ = blobs.delete_refs(&orphans);
    }
    Ok(deleted)
}

/// 清理 Junk 文件夹中过期邮件（默认保留 30 天），返回删除数。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn junk_cleanup(request: JunkCleanupRequestDto) -> Result<usize, String> {
    let JunkCleanupRequestDto {
        account_id,
        retention_days,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let retention_days = retention_days.unwrap_or(30);
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    account_allows_server_write_operations(&account, &config)?;
    let deleted =
        purge_aged_special_use_messages(&store, &paths, &account, &config, "junk", retention_days)?;
    Ok(deleted)
}

/// 训练本地贝叶斯（可选，默认关闭由前端控制）：按 `is_spam` 方向累加 token 计数。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn spam_bayes_train(request: SpamTrainRequestDto) -> Result<(), String> {
    let SpamTrainRequestDto {
        account_id,
        text,
        is_spam,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let tokens = mailbox_core::tokenize_for_bayes(&text);
    let label = if is_spam {
        mailbox_core::BayesLabel::Spam
    } else {
        mailbox_core::BayesLabel::Ham
    };
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .bayes_train(account_id, &tokens, label)
        .map_err(|error| error.to_string())
}

/// 用本地贝叶斯估计文本的垃圾概率；未双向训练返回 `None`。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn spam_bayes_classify(request: SpamClassifyRequestDto) -> Result<SpamClassifyDto, String> {
    let SpamClassifyRequestDto { account_id, text } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let model = store
        .bayes_model(account_id)
        .map_err(|error| error.to_string())?;
    let tokens = mailbox_core::tokenize_for_bayes(&text);
    Ok(SpamClassifyDto {
        spam_probability: model.spam_probability(&tokens),
    })
}
