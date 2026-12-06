use super::*;

/// 标记全部已读请求参数。
#[derive(Debug, Deserialize)]
pub struct MarkAllReadRequestDto {
    /// 按文件夹标已读（优先）。
    pub folder_id: Option<String>,
    /// 按账户标已读（`folder_id` 为空时使用）。
    pub account_id: Option<String>,
}

/// 标记全部已读结果。
#[derive(Debug, Serialize)]
pub struct MarkAllReadResultDto {
    /// `marked`。
    pub marked: u32,
    /// 请求的。
    pub requested: u32,
    /// 逐条失败计数；调用方应据其提示并做权威重查收敛。
    pub failed: u32,
}

/// 将文件夹或账户下本地未读全部标为已读（批量 + outbox）。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn messages_mark_all_read(
    request: MarkAllReadRequestDto,
) -> Result<MarkAllReadResultDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write_blocking(move |store| Ok(messages_mark_all_read_on_store(store, &config, &request)))
        .map_err(|error| error.to_string())?
}

pub(crate) fn messages_mark_all_read_on_store(
    store: &MailboxStore,
    config: &AppConfig,
    request: &MarkAllReadRequestDto,
) -> Result<MarkAllReadResultDto, String> {
    let folder_id = request
        .folder_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|raw| Uuid::parse_str(raw).map_err(|error| error.to_string()))
        .transpose()?;
    let account_id = request
        .account_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|raw| Uuid::parse_str(raw).map_err(|error| error.to_string()))
        .transpose()?;
    if folder_id.is_none() && account_id.is_none() {
        return Err("folder_id or account_id required".to_owned());
    }

    // 循环权威重取未读集合直到无进展：覆盖超过单页上限（5000）的文件夹，
    // 同时让并发新到邮件在下一轮被重查命中；不可标记项在重取中复现时用
    // 已尝试集合防死循环。
    let mut attempted: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
    let mut marked = 0u32;
    let mut failed = 0u32;
    for _ in 0..40 {
        let ids = if let Some(folder_id) = folder_id {
            store
                .list_unread_message_ids_by_folder(folder_id, 5000)
                .map_err(|error| error.to_string())?
        } else {
            store
                .list_unread_message_ids_by_account(
                    account_id.expect("folder/account checked"),
                    5000,
                )
                .map_err(|error| error.to_string())?
        };
        let fresh: Vec<Uuid> = ids
            .into_iter()
            .filter(|id| !attempted.contains(id))
            .collect();
        if fresh.is_empty() {
            break;
        }
        attempted.extend(fresh.iter().copied());
        let batch = execute_message_batch(
            store,
            config,
            MessageBatchRequestDto {
                message_ids: fresh.iter().map(ToString::to_string).collect(),
                action: MessageBatchActionDto::MarkRead,
                batch_limit: Some(1000),
            },
        )?;
        marked += batch.success_count;
        failed += batch.failure_count;
        if batch.success_count == 0 {
            break;
        }
    }
    let requested = marked.saturating_add(failed);
    Ok(MarkAllReadResultDto {
        marked,
        requested,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert_account(store: &MailboxStore, email: &str) -> Account {
        let account = Account {
            id: Uuid::new_v4(),
            email: email.to_owned(),
            display_name: email.to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        };
        store.insert_account(&account).expect("insert account");
        account
    }

    fn insert_inbox(store: &MailboxStore, account_id: Uuid) -> Folder {
        let folder = Folder {
            id: Uuid::new_v4(),
            account_id,
            name: "Inbox".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        };
        store.insert_folder(&folder).expect("insert folder");
        folder
    }

    fn insert_unread(
        store: &MailboxStore,
        account_id: Uuid,
        folder_id: Uuid,
        index: usize,
    ) -> Uuid {
        let id = Uuid::new_v4();
        store
            .insert_message_envelope(&MessageEnvelope {
                id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: None,
                    address: format!("sender{index}@example.com"),
                },
                subject: format!("s{index}"),
                snippet: String::new(),
                seen: false,
                flagged: false,
                pinned: false,
                has_attachment: false,
                date_epoch: None,
                thread_id: None,
                rfc_message_id: None,
                in_reply_to: None,
                snoozed_until_epoch: None,
                category_bucket: None,
                sub_kind: None,
                extracted_code: None,
                is_vip: false,
            })
            .expect("insert message");
        id
    }

    fn readonly_config(email: &str) -> AppConfig {
        let mut config = AppConfig::default();
        config.account_policies.insert(
            email.to_owned(),
            mailbox_core::AccountPolicy {
                allow_automated_tests: false,
                allow_read_tests: false,
                allow_write_tests: false,
                allow_self_send_tests: false,
                read_only: true,
                temporary: false,
                skip_credentials: false,
                note: None,
            },
        );
        config
    }

    #[test]
    fn mark_all_read_marks_entire_folder_and_only_enqueues_current_uids() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account = insert_account(&store, "a@example.com");
        let folder = insert_inbox(&store, account.id);
        let current: Vec<_> = (1..=6u32)
            .map(|uid| {
                (
                    insert_unread(&store, account.id, folder.id, uid as usize),
                    uid,
                )
            })
            .collect();
        crate::tests::map_current_imap_messages_for_test(&store, &folder, &current);
        let archive = insert_unread(&store, account.id, folder.id, 0);
        let result = messages_mark_all_read_on_store(
            &store,
            &AppConfig::default(),
            &MarkAllReadRequestDto {
                folder_id: Some(folder.id.to_string()),
                account_id: None,
            },
        )
        .expect("mark all");
        assert_eq!(result.marked, 7);
        assert_eq!(result.failed, 0);
        assert!(
            store
                .list_unread_message_ids_by_folder(folder.id, 5000)
                .expect("unread")
                .is_empty(),
            "文件夹应无残留未读"
        );
        let pending = store
            .list_pending_outbox_operations(100)
            .expect("pending outbox");
        assert_eq!(pending.len(), current.len());
        assert!(
            pending
                .iter()
                .all(|op| !op.payload_json.contains(&archive.to_string()))
        );
    }

    #[test]
    fn mark_all_read_readonly_account_marks_local_without_outbox() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account = insert_account(&store, "ro@example.com");
        let folder = insert_inbox(&store, account.id);
        for index in 0..3 {
            insert_unread(&store, account.id, folder.id, index);
        }
        let result = messages_mark_all_read_on_store(
            &store,
            &readonly_config("ro@example.com"),
            &MarkAllReadRequestDto {
                folder_id: Some(folder.id.to_string()),
                account_id: None,
            },
        )
        .expect("mark all");
        assert_eq!((result.marked, result.failed), (3, 0));
        assert!(
            store
                .list_pending_outbox_operations(100)
                .expect("pending")
                .is_empty(),
            "只读账户不得入队服务端写操作"
        );
    }

    #[test]
    fn mark_all_read_covers_more_than_single_page() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account = insert_account(&store, "b@example.com");
        let folder = insert_inbox(&store, account.id);
        // 超过单轮 5000 上限,验证循环重取覆盖整个集合。
        for index in 0..5_100 {
            insert_unread(&store, account.id, folder.id, index);
        }
        let result = messages_mark_all_read_on_store(
            &store,
            &AppConfig::default(),
            &MarkAllReadRequestDto {
                folder_id: Some(folder.id.to_string()),
                account_id: None,
            },
        )
        .expect("mark all");
        assert_eq!(result.marked, 5_100);
        assert!(
            store
                .list_unread_message_ids_by_folder(folder.id, 5000)
                .expect("unread")
                .is_empty()
        );
    }

    #[test]
    fn seen_batch_reports_missing_ids_and_keeps_valid_applied() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account = insert_account(&store, "c@example.com");
        let folder = insert_inbox(&store, account.id);
        let valid = insert_unread(&store, account.id, folder.id, 0);
        let missing = Uuid::new_v4();
        let batch = execute_message_batch(
            &store,
            &AppConfig::default(),
            MessageBatchRequestDto {
                message_ids: vec![valid.to_string(), missing.to_string()],
                action: MessageBatchActionDto::MarkRead,
                batch_limit: None,
            },
        )
        .expect("batch");
        assert_eq!((batch.success_count, batch.failure_count), (1, 1));
        assert_eq!(batch.failures[0].message_id, missing.to_string());
        let envelope = store.message_envelope(valid).expect("envelope");
        assert!(envelope.seen, "有效项应被标记,失败项不得拖垮整批");
    }
}
