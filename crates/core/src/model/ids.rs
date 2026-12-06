use super::*;

/// 账户稳定标识。
pub type AccountId = Uuid;
/// 发信身份稳定标识。
pub type IdentityId = Uuid;
/// 签名稳定标识。
pub type SignatureId = Uuid;
/// 文件夹稳定标识。
pub type FolderId = Uuid;
/// 本地邮件稳定标识。
pub type MessageId = Uuid;
/// 本地会话线程稳定标识。
pub type ThreadId = Uuid;
/// 离线待执行操作稳定标识。
pub type OutboxOperationId = Uuid;
/// 定时发送稳定标识。
pub type ScheduledSendId = Uuid;
/// 联系人稳定标识。
pub type ContactId = Uuid;
/// 联系人邮箱稳定标识。
pub type ContactEmailId = Uuid;
/// 联系人电话稳定标识。
pub type ContactPhoneId = Uuid;
/// 联系人分组稳定标识。
pub type ContactGroupId = Uuid;
/// 日历事件稳定标识。
pub type CalendarEventId = Uuid;
/// 日历提醒稳定标识。
pub type CalendarReminderId = Uuid;
/// 日历同步操作稳定标识。
pub type CalendarSyncOperationId = Uuid;
/// 日历同步冲突稳定标识。
pub type CalendarSyncConflictId = Uuid;
/// 待办稳定标识。
pub type TaskId = Uuid;
/// 加密密钥 ID。
pub type CryptoKeyId = Uuid;
/// 虚拟/智能文件夹（保存搜索）ID。
pub type SavedSearchId = Uuid;
/// 临时邮箱地址 ID。
pub type TempMailAddressId = Uuid;

/// 邮箱地址。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmailAddress {
    /// 可选显示名。
    pub display_name: Option<String>,
    /// RFC 5322 addr-spec。
    pub address: String,
}

/// 邮件模板稳定标识。
pub type MailTemplateId = Uuid;
