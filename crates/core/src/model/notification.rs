use super::*;

/// 新邮件系统通知载荷。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewMailNotification {
    /// 所属账户。
    pub account_id: AccountId,
    /// 所属文件夹。
    pub folder_id: FolderId,
    /// 邮件 ID。
    pub message_id: MessageId,
    /// 通知中展示的发件人。
    pub sender: String,
    /// 通知中展示的主题摘要。
    pub subject: String,
    /// 点击通知时用于路由到邮件的 JSON 载荷。
    pub action_json: String,
}

/// 同步本轮结束后的 Windows Toast 聚合摘要（最新 Inbox 邮件 + 未读合计）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewMailToastSummary {
    /// 本轮同步新入库封数（由调用方传入）。
    pub new_count: u32,
    /// 全部账户 Inbox 未读合计。
    pub unread_count: u32,
    /// 最新邮件发件人展示名。
    pub sender: String,
    /// 最新邮件主题（已截断）。
    pub subject: String,
    /// 最新邮件摘要（已截断）。
    pub snippet: String,
    /// 邮件日期 epoch 秒；旧数据可能为空。
    pub date_epoch: Option<i64>,
    /// 所属账户。
    pub account_id: AccountId,
    /// 所属文件夹。
    pub folder_id: FolderId,
    /// 最新邮件 ID。
    pub message_id: MessageId,
    /// 点击通知时用于路由到邮件的 JSON 载荷（预留）。
    pub action_json: String,
}

/// 新邮件通知优先级。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPriority {
    /// 普通新邮件。
    Normal,
    /// 明确标记为 VIP 的联系人来信。
    Vip,
    /// 重要邮件识别预留优先级，当前不做智能分类。
    Important,
}

impl NotificationPriority {
    /// 稳定数据库/API 字符串表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Vip => "vip",
            Self::Important => "important",
        }
    }
}

/// 新邮件通知投递决策。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewMailNotificationDecision {
    /// 展示与点击载荷。
    pub notification: NewMailNotification,
    /// 通知优先级。
    pub priority: NotificationPriority,
    /// 是否应使用强提醒通道。
    pub strong_reminder: bool,
    /// 是否被当前免打扰时段抑制。
    pub suppressed_by_dnd: bool,
}

/// 新邮件通知方式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotificationMode {
    /// 关闭通知。
    Off,
    /// 弹窗通知。
    Banner,
    /// 只更新应用内计数。
    CountOnly,
}

impl NotificationMode {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Banner => "banner",
            Self::CountOnly => "count_only",
        }
    }

    /// 从稳定字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "banner" => Some(Self::Banner),
            "count_only" => Some(Self::CountOnly),
            _ => None,
        }
    }
}

/// 账户或文件夹级通知偏好。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NotificationPreference {
    /// 所属账户。
    pub account_id: AccountId,
    /// 可选文件夹；为空表示账户默认偏好。
    pub folder_id: Option<FolderId>,
    /// 通知方式。
    pub mode: NotificationMode,
    /// 是否播放声音。
    pub sound: bool,
}

/// 全局免打扰时段。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoNotDisturbSchedule {
    /// 是否启用免打扰。
    pub enabled: bool,
    /// 开始分钟，范围 0..1440。
    pub start_minute: u16,
    /// 结束分钟，范围 0..1440。
    pub end_minute: u16,
    /// 是否完全免打扰，包含 VIP。
    pub suppress_vip: bool,
}

impl DoNotDisturbSchedule {
    /// 判断给定本地分钟是否处于免打扰窗口。
    #[must_use]
    pub fn is_active_at(&self, minute_of_day: u16, is_vip: bool) -> bool {
        if !self.enabled || (is_vip && !self.suppress_vip) {
            return false;
        }
        if self.start_minute == self.end_minute {
            return true;
        }
        if self.start_minute < self.end_minute {
            minute_of_day >= self.start_minute && minute_of_day < self.end_minute
        } else {
            minute_of_day >= self.start_minute || minute_of_day < self.end_minute
        }
    }
}
