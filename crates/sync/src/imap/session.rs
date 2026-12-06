use super::sync::{build_folder_consumer, finalize_folder_cycle};
use super::*;

/// 同账户跨文件夹共享的已认证 IMAP 会话。
///
/// 惰性打开：首个文件夹周期需要会话时才 `LOGIN`；任一文件夹出错即丢弃连接，
/// 下一文件夹自动重连，避免坏会话污染后续 mailbox。一个同步任务内串行使用，
/// 天然满足「会话不被并发操作同一 mailbox」的约束。
pub struct SharedImapSession<'a> {
    client: &'a AsyncImapClient,
    username: &'a str,
    secret: &'a str,
    secret_kind: ImapAuthKind,
    session: Option<(ImapSession, bool)>,
    allow_qresync: bool,
}

impl<'a> SharedImapSession<'a> {
    /// 为某账户的一次同步运行建共享会话持有者（尚未连接）。
    #[must_use]
    pub fn new(client: &'a AsyncImapClient, auth: &ImapAuth<'a>) -> Self {
        Self {
            client,
            username: auth.username,
            secret: auth.secret,
            secret_kind: auth.secret_kind,
            session: None,
            allow_qresync: true,
        }
    }

    async fn session(&mut self) -> AppResult<&mut (ImapSession, bool)> {
        if self.session.is_none() {
            self.session = Some(
                self.client
                    .open_cycle_session(
                        self.username,
                        self.secret,
                        self.secret_kind,
                        self.allow_qresync,
                    )
                    .await?,
            );
        }
        self.session
            .as_mut()
            .ok_or_else(|| AppError::validation("IMAP_SESSION", "imap session not open"))
    }

    /// 在同一会话中先执行目录发现，再按需同步文件夹。
    ///
    /// # Errors
    ///
    /// 登录或 LIST 命令失败时返回错误。
    pub async fn discover_folders(
        &mut self,
    ) -> AppResult<Vec<(mailbox_core::Folder, Option<char>)>> {
        let client = self.client;
        let result = client
            .list_folder_entries_on_session(&mut self.session().await?.0)
            .await;
        if result.is_err() {
            self.session = None;
        }
        result
    }

    /// 在共享会话上执行单夹例行周期（`EXAMINE`+信封+FLAGS 对账）。
    ///
    /// # Errors
    ///
    /// 会话打开、周期执行或本地事务失败时返回错误；会话级失败会自动丢弃连接，
    /// 使下一文件夹重连后再试。
    pub async fn run_folder_cycle(
        &mut self,
        db: &DbService,
        request: &ImapFolderSyncRequest<'_>,
        reconcile_enabled: bool,
    ) -> AppResult<(ImapSyncReport, Option<AppResult<ImapReconcileReport>>)> {
        let mut consumer = build_folder_consumer(db, request, reconcile_enabled).await?;
        let mut outcome = self.cycle_on_session(request, &mut consumer).await;
        if self.session.as_ref().is_some_and(|(_, enabled)| *enabled)
            && matches!(&outcome, Err(AppError::Network { code, .. }) if code == "IMAP_RECONCILE_STREAM")
        {
            // 只有命令无法排空才需要重连。旧可信基线尚未推进，重建消费器可接续已提交的信封。
            self.session = None;
            self.allow_qresync = false;
            consumer = build_folder_consumer(db, request, reconcile_enabled).await?;
            outcome = self.cycle_on_session(request, &mut consumer).await;
        }
        match outcome {
            Ok(outcome) => {
                finalize_folder_cycle(db, request, consumer, outcome, reconcile_enabled).await
            }
            Err(error) => {
                // 任何错误都保守丢弃连接：下一文件夹会重新 LOGIN。
                self.session = None;
                Err(error)
            }
        }
    }

    async fn cycle_on_session(
        &mut self,
        request: &ImapFolderSyncRequest<'_>,
        consumer: &mut ServiceEnvelopeBatchConsumer,
    ) -> AppResult<FolderCycleOutcome> {
        let client = self.client;
        let (session, qresync) = self.session().await?;
        client
            .folder_cycle_on_session_with_qresync(
                session,
                &request.folder.path,
                request.batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT),
                consumer,
                *qresync,
            )
            .await
    }

    /// 关闭共享会话（同步运行结束时调用）。
    pub async fn close(&mut self) {
        if let Some((session, _)) = self.session.take() {
            AsyncImapClient::close_session(session).await;
        }
    }

    /// 中断的命令可能留下未消费的回复，丢弃连接并在下次调用时重新登录。
    pub fn discard(&mut self) {
        self.session = None;
    }
}
