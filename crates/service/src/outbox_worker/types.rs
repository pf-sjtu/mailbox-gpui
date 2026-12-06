use super::*;

pub(crate) const OUTBOX_FALLBACK_INTERVAL: Duration = Duration::from_mins(10);
pub(crate) static OUTBOX_REPLAY_GATE: std::sync::LazyLock<tokio::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));
/// 发件箱操作入队或取消锁屏后唤醒回放循环。
pub(crate) static OUTBOX_WAKE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);
/// 定时发送新增/改期/取消后唤醒派发循环。
pub(crate) static SCHEDULED_WAKE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

/// 供存储写入入口或外部调用唤醒发件箱后台回放。
pub fn wake_outbox_worker() {
    OUTBOX_WAKE.notify_one();
}

/// 供定时发送写入入口唤醒定时派发后台任务。
pub fn wake_scheduled_worker() {
    SCHEDULED_WAKE.notify_one();
}

pub(crate) struct AppBackendResolver {
    pub(crate) store: Arc<Mutex<MailboxStore>>,
    pub(crate) config: AppConfig,
    pub(crate) cache: Mutex<HashMap<Uuid, Arc<dyn MailBackend>>>,
}

impl AppBackendResolver {
    pub(crate) fn new(store: Arc<Mutex<MailboxStore>>, config: AppConfig) -> Self {
        Self {
            store,
            config,
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn account_allows_server_write(&self, account: &mailbox_core::Account) -> bool {
        // 消息级写回仍仅 IMAP；Exchange 文件夹写回走 AppOutboxExecutor 旁路。
        if account.protocol != ProtocolKind::ImapSmtp {
            return false;
        }
        crate::message::account_allows_server_write_operations(account, &self.config).is_ok()
    }
}

impl BackendResolver for AppBackendResolver {
    fn backend_for(&self, account_id: Uuid) -> Option<Arc<dyn MailBackend>> {
        if let Ok(cache) = self.cache.lock() {
            if let Some(backend) = cache.get(&account_id) {
                return Some(Arc::clone(backend));
            }
        }
        let guard = self.store.lock().ok()?;
        let account = load_account(&guard, account_id).ok()?;
        if !self.account_allows_server_write(&account) {
            return None;
        }
        let server_config = load_or_infer_server_config(&guard, &account).ok()?;
        let credentials = resolve_imap_credentials_fresh(account_id, &account).ok()?;
        let client: AsyncImapClient = build_imap_client(account_id, &server_config, &guard).ok()?;
        let username = login_username(&account, &server_config);
        let backend: Arc<dyn MailBackend> = Arc::new(ImapMailboxBackend::new(
            account_id,
            Arc::clone(&self.store),
            Arc::new(client),
            ImapBackendAuth {
                username,
                secret: credentials.secret,
                secret_kind: credentials.secret_kind,
            },
        ));
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(account_id, Arc::clone(&backend));
        }
        Some(backend)
    }
}

/// 消息级经 `BackendOutboxExecutor`；文件夹级旁路 IMAP/EWS 客户端。
pub(crate) struct AppOutboxExecutor {
    pub(crate) message: BackendOutboxExecutor<AppBackendResolver>,
    pub(crate) store: Arc<Mutex<MailboxStore>>,
    pub(crate) config: AppConfig,
}

pub(crate) struct ImapCopyJob {
    pub(crate) username: String,
    pub(crate) secret: String,
    pub(crate) kind: ImapAuthKind,
    pub(crate) client: AsyncImapClient,
    pub(crate) source_path: String,
    pub(crate) target_path: String,
    pub(crate) uid: u32,
}

pub(crate) struct ImapAppendJob {
    pub(crate) username: String,
    pub(crate) secret: String,
    pub(crate) kind: ImapAuthKind,
    pub(crate) client: AsyncImapClient,
    pub(crate) mailbox: String,
    pub(crate) rfc822: Vec<u8>,
    pub(crate) replace: Option<(u32, u64)>,
    pub(crate) message_id: Uuid,
    pub(crate) folder_id: Uuid,
}

#[async_trait]
impl OutboxReplayExecutor for AppOutboxExecutor {
    async fn replay_outbox_operation(&self, operation: &OutboxOperation) -> AppResult<()> {
        match operation.kind {
            OutboxOperationKind::CreateFolder
            | OutboxOperationKind::DeleteFolder
            | OutboxOperationKind::RenameFolder
            | OutboxOperationKind::SetFolderSubscription => {
                self.replay_imap_folder_op(operation).await
            }
            OutboxOperationKind::MoveFolder => self.replay_ews_move_folder(operation).await,
            OutboxOperationKind::Copy
                if self.account_protocol(operation.account_id) == Some(ProtocolKind::ImapSmtp) =>
            {
                self.replay_imap_copy(operation).await
            }
            OutboxOperationKind::Copy
                if self.account_protocol(operation.account_id) == Some(ProtocolKind::Exchange) =>
            {
                self.replay_ews_copy(operation).await
            }
            OutboxOperationKind::SetFlags
            | OutboxOperationKind::Move
            | OutboxOperationKind::Delete
                if self.account_protocol(operation.account_id) == Some(ProtocolKind::Exchange) =>
            {
                self.replay_ews_message_op(operation).await
            }
            OutboxOperationKind::Delete
                if self.account_protocol(operation.account_id) == Some(ProtocolKind::ImapSmtp) =>
            {
                self.replay_imap_delete(operation).await
            }
            OutboxOperationKind::AppendDraft
                if self.account_protocol(operation.account_id) == Some(ProtocolKind::ImapSmtp) =>
            {
                self.replay_imap_append_draft(operation).await
            }
            OutboxOperationKind::AppendDraft
                if self.account_protocol(operation.account_id) == Some(ProtocolKind::Exchange) =>
            {
                self.replay_ews_append_draft(operation).await
            }
            _ => self.message.replay_outbox_operation(operation).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_next_sleep_uses_nearest_due_or_ten_min_fallback() {
        let fallback = Duration::from_mins(10);
        assert_eq!(compute_next_sleep(None, 1_000, fallback), fallback);
        assert_eq!(
            compute_next_sleep(Some(1_045), 1_000, fallback),
            Duration::from_secs(45)
        );
        assert_eq!(compute_next_sleep(Some(9_000), 1_000, fallback), fallback);
        assert_eq!(
            compute_next_sleep(Some(990), 1_000, fallback),
            Duration::from_secs(5)
        );
    }

    #[tokio::test]
    async fn outbox_and_scheduled_wake_notifies_interrupt_sleep_immediately() {
        tokio::time::timeout(Duration::from_millis(300), async {
            let waiter = tokio::spawn(async {
                tokio::select! {
                    () = OUTBOX_WAKE.notified() => true,
                    () = tokio::time::sleep(Duration::from_mins(10)) => false,
                }
            });
            tokio::task::yield_now().await;
            wake_outbox_worker();
            assert!(waiter.await.expect("join"));
        })
        .await
        .expect("OUTBOX_WAKE must interrupt 10min sleep");

        tokio::time::timeout(Duration::from_millis(300), async {
            let waiter = tokio::spawn(async {
                tokio::select! {
                    () = SCHEDULED_WAKE.notified() => true,
                    () = tokio::time::sleep(Duration::from_mins(10)) => false,
                }
            });
            tokio::task::yield_now().await;
            wake_scheduled_worker();
            assert!(waiter.await.expect("join"));
        })
        .await
        .expect("SCHEDULED_WAKE must interrupt 10min sleep");
    }
}
