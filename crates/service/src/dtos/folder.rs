// folder 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 文件夹列表请求参数。
#[derive(Debug, Deserialize)]
pub struct FolderListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 文件夹新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct FolderUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: Option<String>,
    /// 名称。
    pub name: String,
    /// 路径。
    pub path: String,
    /// 特殊用途。
    pub special_use: Option<String>,
    /// 是否已订阅。
    pub subscribed: Option<bool>,
    /// IMAP属性。
    pub imap_attributes: Option<Vec<String>>,
}

/// 文件夹设置订阅请求参数。
#[derive(Debug, Deserialize)]
pub struct FolderSetSubscriptionRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 是否已订阅。
    pub subscribed: bool,
}

/// 文件夹设置特殊用途请求参数。
#[derive(Debug, Deserialize)]
pub struct FolderSetSpecialUseRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 特殊用途。
    pub special_use: Option<String>,
}

/// 文件夹数据。
#[derive(Debug, Serialize)]
pub struct FolderDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 名称。
    pub name: String,
    /// 路径。
    pub path: String,
    /// 特殊用途。
    pub special_use: Option<String>,
    /// 角色已确认支持清空。
    pub can_empty: bool,
    /// 可由用户指定为清空目标。
    #[serde(default)]
    pub can_assign_empty: bool,
    /// 已有用户指定（可能需要再次同步）。
    #[serde(default)]
    pub user_empty_role: bool,
    /// 系统文件夹不可重命名、删除或改变父级。
    pub system: bool,
    /// 是否已订阅。
    pub subscribed: bool,
    /// 是否仅本地。
    pub local_only: bool,
    /// IMAP LIST 确认的层级分隔符。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap_delimiter: Option<char>,
    /// 父文件夹 id；根为 null。
    #[serde(default)]
    pub parent_id: Option<String>,
    /// 本地同级排序（越小越靠前）；无 meta 时为 null。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_order: Option<i64>,
}

/// 文件夹移动请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct FolderMoveRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 新父文件夹 id；缺省/空 = 账户根。
    #[serde(default)]
    pub new_parent_id: Option<String>,
    /// 同级锚点：插到该 sibling 之前；缺省 = 父下末尾。
    #[serde(default)]
    pub before_folder_id: Option<String>,
    /// 兼容旧客户端的字段。改层级使用缓存的服务器 LIST 分隔符。
    #[serde(default)]
    pub separator: String,
}

/// 文件夹创建请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct FolderCreateRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 父文件夹路径，空串表示根命名空间。
    pub parent_path: String,
    /// 名称。
    pub name: String,
    /// 兼容旧客户端。IMAP 路径使用服务器 LIST 分隔符。
    #[serde(default)]
    pub separator: String,
    /// 可选指定特殊用途。
    pub special_use: Option<String>,
    /// 仅本地文件夹：不映射服务端，不入 outbox。
    pub local_only: bool,
}

/// 文件夹重命名请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct FolderRenameRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 新名称。
    pub new_name: String,
    /// 兼容旧客户端。IMAP 路径使用服务器 LIST 分隔符。
    #[serde(default)]
    pub separator: String,
}

/// 文件夹删除请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct FolderDeleteRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
}

/// 文件夹设置颜色请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct FolderSetColorRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 颜色。
    pub color: Option<String>,
}

/// 文件夹操作数据。
#[derive(Debug, Serialize)]
pub struct FolderOperationDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 入队同步操作标识。
    pub queued_sync_operation_id: Option<String>,
}

/// 已保存搜索新增或更新请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SavedSearchUpsertRequestDto {
    /// 为空时新建。
    pub id: Option<String>,
    /// 名称。
    pub name: String,
    /// 账户标识。
    pub account_id: Option<String>,
    /// 查询。
    pub query: String,
    /// 颜色。
    pub color: Option<String>,
    /// 排序顺序。
    pub sort_order: i64,
}

/// 已保存搜索删除请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SavedSearchDeleteRequestDto {
    /// 标识。
    pub id: String,
}

/// 已保存搜索数据。
#[derive(Debug, Serialize)]
pub struct SavedSearchDto {
    /// 标识。
    pub id: String,
    /// 名称。
    pub name: String,
    /// 账户标识。
    pub account_id: Option<String>,
    /// 查询。
    pub query: String,
    /// 颜色。
    pub color: Option<String>,
    /// 排序顺序。
    pub sort_order: i64,
}

impl SavedSearchDto {
    pub(crate) fn from_saved_search(search: mailbox_core::SavedSearch) -> Self {
        Self {
            id: search.id.to_string(),
            name: search.name,
            account_id: search.account_id.map(|id| id.to_string()),
            query: search.query,
            color: search.color,
            sort_order: search.sort_order,
        }
    }
}

/// 发件人过滤列表请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SenderFilterListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 发件人过滤新增或更新请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SenderFilterUpsertRequestDto {
    /// 标识。
    pub id: Option<String>,
    /// 账户标识。
    pub account_id: Option<String>,
    /// `block` 或 `allow`。
    pub kind: String,
    /// `address` 或 `domain`。
    pub scope: String,
    /// 地址或域名（写入前归一化）。
    pub pattern: String,
}

/// 发件人过滤删除请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SenderFilterDeleteRequestDto {
    /// 标识。
    pub id: String,
}

/// 发件人过滤数据。
#[derive(Debug, Serialize)]
pub struct SenderFilterDto {
    /// 标识。
    pub id: String,
    /// 账户标识。
    pub account_id: Option<String>,
    /// 类型。
    pub kind: String,
    /// 范围。
    pub scope: String,
    /// 匹配模式。
    pub pattern: String,
}

impl SenderFilterDto {
    pub(crate) fn from_filter(filter: mailbox_core::SenderFilter) -> Self {
        Self {
            id: filter.id.to_string(),
            account_id: filter.account_id.map(|id| id.to_string()),
            kind: filter.kind.as_str().to_owned(),
            scope: filter.scope.as_str().to_owned(),
            pattern: filter.pattern,
        }
    }
}

/// 垃圾邮件判定信号请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SpamSignalsRequestDto {
    /// 邮件头 `(name, value)` 列表。
    pub headers: Vec<(String, String)>,
}

/// 垃圾邮件判定信号数据。
#[derive(Debug, Serialize)]
pub struct SpamSignalsDto {
    /// 是否已标星。
    pub flagged: bool,
    /// 评分。
    pub score: Option<f64>,
    /// SPF。
    pub spf: Option<String>,
    /// DKIM。
    pub dkim: Option<String>,
    /// DMARC。
    pub dmarc: Option<String>,
}

/// 标记未垃圾邮件请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MarkNotJunkRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 目标文件夹标识。
    pub target_folder_id: String,
    /// 是否把发件人隐式加入白名单（误判恢复）。
    pub whitelist_sender: bool,
}

/// 垃圾邮件清理请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct JunkCleanupRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 保留天数，默认 30。
    pub retention_days: Option<u32>,
}

/// 垃圾邮件训练请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SpamTrainRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 文本。
    pub text: String,
    /// 是否垃圾邮件。
    pub is_spam: bool,
}

/// 垃圾邮件判定请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct SpamClassifyRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 文本。
    pub text: String,
}

/// 垃圾邮件判定数据。
#[derive(Debug, Serialize)]
pub struct SpamClassifyDto {
    /// 已训练时返回垃圾概率（0-1），未双向训练为 `None`。
    pub spam_probability: Option<f64>,
}

/// 文件夹未读数据。
#[derive(Debug, Serialize)]
pub struct FolderUnreadDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 未读。
    pub unread: u32,
}

impl FolderUpsertRequestDto {
    pub(crate) fn into_folder(self) -> Result<Folder, String> {
        let account_id = Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?;
        let id = self
            .folder_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_else(Uuid::new_v4);
        let explicit_special_use = self
            .special_use
            .as_deref()
            .map(parse_special_use)
            .transpose()?;
        let inferred_special_use = self.imap_attributes.as_deref().map_or_else(
            || infer_special_use(&self.name, &self.path, std::iter::empty()),
            |attributes| {
                infer_special_use(
                    &self.name,
                    &self.path,
                    attributes.iter().map(String::as_str),
                )
            },
        );
        Ok(Folder {
            id,
            account_id,
            name: self.name,
            path: self.path,
            special_use: explicit_special_use.or(inferred_special_use),
            subscribed: self.subscribed.unwrap_or(true),
            parent_id: None,
        })
    }
}

impl FolderDto {
    pub(crate) fn from_folder(folder: Folder) -> Self {
        Self::from_folder_with_local_meta(folder, None)
    }

    pub(crate) fn from_folder_with_local_meta(
        folder: Folder,
        metadata: Option<&mailbox_core::FolderLocalMeta>,
    ) -> Self {
        Self {
            folder_id: folder.id.to_string(),
            account_id: folder.account_id.to_string(),
            name: folder.name,
            path: folder.path,
            can_empty: false,
            can_assign_empty: false,
            user_empty_role: false,
            system: folder.special_use.is_some(),
            special_use: folder
                .special_use
                .map(|special_use| special_use.as_str().to_owned()),
            subscribed: folder.subscribed,
            local_only: metadata.is_some_and(|meta| meta.local_only),
            imap_delimiter: None,
            parent_id: folder.parent_id.map(|id| id.to_string()),
            sort_order: metadata.and_then(|meta| meta.sort_order),
        }
    }
}
