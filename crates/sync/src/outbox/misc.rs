use super::*;

impl<R: BackendResolver> BackendOutboxExecutor<R> {
    /// 创建执行器。
    pub const fn new(resolver: R) -> Self {
        Self { resolver }
    }

    pub(crate) fn backend(&self, account_id: Uuid) -> AppResult<Arc<dyn MailBackend>> {
        self.resolver.backend_for(account_id).ok_or_else(|| {
            AppError::validation(
                "OUTBOX_NO_BACKEND",
                format!("no backend available for account {account_id}"),
            )
        })
    }
}

#[async_trait]
impl<R: BackendResolver> OutboxReplayExecutor for BackendOutboxExecutor<R> {
    async fn replay_outbox_operation(&self, operation: &OutboxOperation) -> AppResult<()> {
        let action = plan_outbox_action(operation)?;
        match action {
            PlannedOutboxAction::Move {
                message_id,
                target_folder_id,
            } => self
                .backend(operation.account_id)?
                .move_message(message_id, target_folder_id)
                .await
                .map(|_| ()),
            PlannedOutboxAction::SetFlags { message_id, patch } => {
                self.backend(operation.account_id)?
                    .set_flags(message_id, patch)
                    .await
            }
            PlannedOutboxAction::SetFolderSubscription { .. } => Err(AppError::validation(
                "OUTBOX_FOLDER_OP_REQUIRES_APP_EXECUTOR",
                "folder subscription write-back is handled by AppOutboxExecutor (IMAP)",
            )),
            PlannedOutboxAction::Send => Err(AppError::validation(
                "OUTBOX_SEND_NOT_WIRED",
                "Send outbox operations are not replayed; compose_send already submitted the message",
            )),
            // Delete 不能只 set \Deleted——必须配 UID EXPUNGE 或重定向到 Trash，否则邮件
            // 在服务端仍可见。当前不静默上报成功，返回结构化错误保留 pending，待删除接口接入。
            PlannedOutboxAction::Delete { .. } => Err(AppError::validation(
                "OUTBOX_DELETE_REQUIRES_APP_EXECUTOR",
                "server delete is handled by AppOutboxExecutor (IMAP UID EXPUNGE / EWS DeleteItem)",
            )),
            PlannedOutboxAction::Copy { .. } => Err(AppError::validation(
                "OUTBOX_COPY_REQUIRES_APP_EXECUTOR",
                "copy server write-back is handled by AppOutboxExecutor (IMAP UID COPY / EWS CopyItem)",
            )),
            PlannedOutboxAction::AppendDraft { .. } => Err(AppError::validation(
                "OUTBOX_APPEND_REQUIRES_APP_EXECUTOR",
                "draft append is handled by AppOutboxExecutor (IMAP APPEND / EWS CreateItem SaveOnly)",
            )),
            // 文件夹级写回由 app 层 `AppOutboxExecutor` 旁路 IMAP/EWS 客户端执行；
            // 纯 `BackendOutboxExecutor`（单元测试/无 folder 解析器）仍返回结构化 pending。
            PlannedOutboxAction::CreateFolder { .. }
            | PlannedOutboxAction::DeleteFolder { .. }
            | PlannedOutboxAction::RenameFolder { .. }
            | PlannedOutboxAction::MoveFolder { .. } => Err(AppError::validation(
                "OUTBOX_FOLDER_OP_REQUIRES_APP_EXECUTOR",
                "folder server write-back is handled by AppOutboxExecutor (IMAP/EWS)",
            )),
        }
    }
}
