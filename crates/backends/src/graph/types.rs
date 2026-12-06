use super::*;

/// Graph API 基址（v1.0）。
pub const GRAPH_BASE_URL: &str = "https://graph.microsoft.com/v1.0";

/// 用于派生稳定本地 ID 的命名空间常量（区分 Graph 与其他后端）。
pub(crate) const GRAPH_NAMESPACE: Uuid = Uuid::from_u128(0x6d61_696c_626f_785f_6772_6170_6831_0001);

/// Graph 连接配置（不含 access token）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphConnectionConfig {
    /// 所属账户。
    pub account_id: AccountId,
    /// API 基址，默认 [`GRAPH_BASE_URL`]。
    pub base_url: String,
}

impl GraphConnectionConfig {
    /// 用默认基址创建。
    #[must_use]
    pub fn new(account_id: AccountId) -> Self {
        Self {
            account_id,
            base_url: GRAPH_BASE_URL.to_owned(),
        }
    }
}

/// Graph OAuth 鉴权（仅 access token，按引用传入避免落库）。
#[derive(Debug, Clone, Copy)]
pub struct GraphAuth<'a> {
    /// OAuth access token。
    pub access_token: &'a str,
}
