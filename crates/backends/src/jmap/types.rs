use super::*;

pub(crate) const JMAP_MAIL_CAPABILITY: &str = "urn:ietf:params:jmap:mail";

/// JMAP Mail 连接配置。token 不应放入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JmapConnectionConfig {
    /// 本地账户 ID。
    pub account_id: AccountId,
    /// JMAP API URL，通常来自 session resource 的 `apiUrl`。
    pub api_url: String,
    /// JMAP 服务端 accountId。
    pub jmap_account_id: String,
    /// 请求超时。
    pub timeout: Duration,
}

/// JMAP OAuth/Bearer 鉴权材料。调用者负责从 keyring 读取。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapAuth<'a> {
    /// Bearer access token。
    pub access_token: &'a str,
}

/// JMAP `MailBackend` 适配器持有的运行期鉴权材料。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapBackendAuth {
    /// Bearer access token。
    pub access_token: String,
}

/// JMAP Mailbox 简化模型。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JmapMailbox {
    /// JMAP mailbox id。
    pub id: String,
    /// 展示名称。
    pub name: String,
    /// 父 mailbox id。
    pub parent_id: Option<String>,
    /// role，如 inbox/sent/drafts/trash/junk/archive。
    pub role: Option<String>,
    /// 排序位置。
    pub sort_order: u32,
}

/// JMAP Email 简化模型。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JmapEmail {
    /// 服务器接收时间，缺失时使用邮件发送时间。
    #[serde(default)]
    pub date_epoch: Option<i64>,
    /// JMAP email id。
    pub id: String,
    /// 所属 mailbox ids。
    pub mailbox_ids: Vec<String>,
    /// keywords。
    pub keywords: Vec<String>,
    /// 发件人。
    pub from: Option<EmailAddress>,
    /// 主题。
    pub subject: String,
    /// 摘要。
    pub preview: String,
    /// 是否有附件。
    pub has_attachment: bool,
    /// RFC Message-ID 数组；缺省/null 保持 None，通常仅一项。
    #[serde(default)]
    pub message_ids: Option<Vec<String>>,
    /// RFC In-Reply-To 数组。
    #[serde(default)]
    pub in_reply_to: Option<Vec<String>>,
    /// RFC References 有序数组。
    #[serde(default)]
    pub references: Option<Vec<String>>,
}

impl JmapEmail {
    /// RFC 8621 asMessageIds 去掉尖括号；恢复为存储解析器接收的标准头字段形态。
    #[must_use]
    pub fn references_header(&self) -> Option<String> {
        format_rfc_ids(self.references.as_deref())
    }
}

pub(super) fn format_rfc_ids(ids: Option<&[String]>) -> Option<String> {
    let tokens: Vec<_> = ids?
        .iter()
        .map(|id| {
            id.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .trim()
        })
        .filter(|id| !id.is_empty())
        .map(|id| format!("<{id}>"))
        .collect();
    (!tokens.is_empty()).then(|| tokens.join(" "))
}

/// JMAP changes 响应。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JmapChanges {
    /// 新 state。
    pub new_state: String,
    /// 还需使用新 state 请求下一页。
    #[serde(default)]
    pub has_more_changes: bool,
    /// 新建对象 ID。
    pub created: Vec<String>,
    /// 更新对象 ID。
    pub updated: Vec<String>,
    /// 删除对象 ID。
    pub destroyed: Vec<String>,
    /// 服务端无法计算增量。
    pub cannot_calculate_changes: bool,
}

/// JMAP 请求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JmapRequest {
    /// 使用能力。
    pub using: Vec<String>,
    /// 方法调用。
    #[serde(rename = "methodCalls")]
    pub method_calls: Vec<JmapMethodCall>,
}

/// JMAP 方法调用。
///
/// RFC 8620 要求 `methodCalls` / `methodResponses` 的每项序列化为三元数组
/// `[methodName, arguments, callId]`，因此这里手写 `Serialize` / `Deserialize`
/// 而非派生对象表示法。
#[derive(Debug, Clone, PartialEq)]
pub struct JmapMethodCall {
    /// 方法名。
    pub name: String,
    /// 参数。
    pub arguments: Value,
    /// client call id。
    pub call_id: String,
}

impl Serialize for JmapMethodCall {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeTuple;
        let mut tuple = serializer.serialize_tuple(3)?;
        tuple.serialize_element(&self.name)?;
        tuple.serialize_element(&self.arguments)?;
        tuple.serialize_element(&self.call_id)?;
        tuple.end()
    }
}

impl<'de> Deserialize<'de> for JmapMethodCall {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let (name, arguments, call_id) = <(String, Value, String)>::deserialize(deserializer)?;
        Ok(Self {
            name,
            arguments,
            call_id,
        })
    }
}
