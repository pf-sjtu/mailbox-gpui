//! 判定出站授权快照不含原文/字典，使网络等待无需占有可变脱敏会话。
use super::{AppResult, DeidSession};

pub(crate) struct JevSendAuthorization {
    _private: (),
}

impl DeidSession {
    #[allow(
        clippy::unused_self,
        reason = "授权标记只能从现有脱敏会话取得，不复制正文或字典"
    )]
    pub(crate) const fn jev_send_authorization(&self) -> JevSendAuthorization {
        JevSendAuthorization { _private: () }
    }
}

#[allow(clippy::disallowed_methods)]
pub(crate) async fn llm_send_jev_authorized(
    _authorization: &JevSendAuthorization,
    client: &mailbox_core::JevClientConfig,
    api_key: Option<&str>,
    state: &serde_json::Value,
    questions: &serde_json::Value,
) -> AppResult<serde_json::Value> {
    crate::network_policy::require_network_access()?;
    mailbox_core::send_jev_questions(client, api_key, state, questions).await
}
