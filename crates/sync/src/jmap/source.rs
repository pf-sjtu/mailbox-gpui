use super::*;

/// JMAP 网络源抽象，生产实现包一层 `JmapClient`，测试用 fake。
///
/// 方法不接收鉴权参数，由实现持有运行期 token；这样同步编排无需感知凭据。
#[async_trait]
pub trait JmapSource: Send + Sync {
    /// 拉取全部 mailbox。
    async fn list_mailboxes(&self) -> AppResult<Vec<JmapMailbox>>;

    /// 取当前 `Email` 对象集合的 state 字符串。
    async fn email_state(&self) -> AppResult<String>;

    /// 返回账户级快照分页和对应的查询状态。
    async fn query_account_email_page(
        &self,
        _position: u32,
        _limit: u32,
    ) -> AppResult<(String, Vec<String>)> {
        Err(AppError::validation(
            "JMAP_ACCOUNT_QUERY_UNAVAILABLE",
            "账户级查询不可用",
        ))
    }

    /// 查询某 mailbox 内的 email id 分页。
    async fn query_email_ids(
        &self,
        mailbox_id: &str,
        position: u32,
        limit: u32,
    ) -> AppResult<Vec<String>>;

    /// 批量获取 email 元数据。
    async fn get_emails(&self, ids: &[String]) -> AppResult<Vec<JmapEmail>>;

    /// 基于 state 拉取 `Email` 增量。
    async fn email_changes(&self, since_state: &str) -> AppResult<JmapChanges>;
}

/// 生产 `JmapSource`，包装 `JmapClient` 与运行期 Bearer token。
pub struct JmapNetworkSource {
    pub(crate) client: JmapClient,
    pub(crate) auth: JmapBackendAuth,
}

impl JmapNetworkSource {
    /// 创建网络源。
    #[must_use]
    pub const fn new(client: JmapClient, auth: JmapBackendAuth) -> Self {
        Self { client, auth }
    }

    pub(crate) fn auth(&self) -> JmapAuth<'_> {
        JmapAuth {
            access_token: &self.auth.access_token,
        }
    }
}

#[async_trait]
impl JmapSource for JmapNetworkSource {
    async fn query_account_email_page(
        &self,
        position: u32,
        limit: u32,
    ) -> AppResult<(String, Vec<String>)> {
        self.client
            .query_account_email_page(&self.auth(), position, limit)
            .await
    }
    async fn list_mailboxes(&self) -> AppResult<Vec<JmapMailbox>> {
        self.client.list_mailboxes(&self.auth()).await
    }

    async fn email_state(&self) -> AppResult<String> {
        self.client.email_state(&self.auth()).await
    }

    async fn query_email_ids(
        &self,
        mailbox_id: &str,
        position: u32,
        limit: u32,
    ) -> AppResult<Vec<String>> {
        self.client
            .query_email_ids(&self.auth(), mailbox_id, position, limit)
            .await
    }

    async fn get_emails(&self, ids: &[String]) -> AppResult<Vec<JmapEmail>> {
        self.client.get_emails(&self.auth(), ids).await
    }

    async fn email_changes(&self, since_state: &str) -> AppResult<JmapChanges> {
        self.client.email_changes(&self.auth(), since_state).await
    }
}
