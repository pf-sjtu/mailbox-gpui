use super::*;

impl EwsClient {
    /// 创建客户端。
    #[must_use]
    pub fn new(config: EwsConnectionConfig, http: reqwest::Client) -> Self {
        Self {
            config,
            http,
            preview_support: std::sync::Arc::default(),
        }
    }

    /// 用默认 HTTP 客户端创建（EWS 用更长超时：NTLM 两轮 + SOAP）。
    ///
    /// # Errors
    ///
    /// 当构造 HTTP 客户端失败时返回错误。
    pub fn with_config(config: EwsConnectionConfig) -> AppResult<Self> {
        use std::time::Duration;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(45))
            .pool_idle_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(2)
            .tcp_nodelay(true)
            .user_agent("MailboxDesktop/0.1 (ews; +https://github.com/local/mailbox)")
            .build()
            .map_err(|error| network_error("EWS_CLIENT_BUILD_FAILED", error.to_string()))?;
        Ok(Self::new(config, http))
    }
}
