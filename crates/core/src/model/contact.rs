use super::*;

/// 联系人来源。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContactSource {
    /// 用户手动维护。
    Manual,
    /// 文件导入。
    Imported,
    /// 从邮件地址保存。
    AutoFromMail,
    /// 企业地址簿。
    Enterprise,
}

impl ContactSource {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Imported => "imported",
            Self::AutoFromMail => "auto_from_mail",
            Self::Enterprise => "enterprise",
        }
    }
}

/// 联系人邮箱类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContactEmailKind {
    /// 工作邮箱。
    Work,
    /// 家庭邮箱。
    Home,
    /// 其他邮箱。
    Other,
}

impl ContactEmailKind {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Home => "home",
            Self::Other => "other",
        }
    }
}

/// 联系人电话类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContactPhoneKind {
    /// 工作电话。
    Work,
    /// 家庭电话。
    Home,
    /// 手机。
    Mobile,
    /// 其他电话。
    Other,
}

impl ContactPhoneKind {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Home => "home",
            Self::Mobile => "mobile",
            Self::Other => "other",
        }
    }
}

/// 联系人主记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Contact {
    /// 联系人 ID。
    pub id: ContactId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 显示名。
    pub display_name: String,
    /// 姓。
    pub family_name: Option<String>,
    /// 名。
    pub given_name: Option<String>,
    /// 排序键。
    pub sort_key: String,
    /// 来源。
    pub source: ContactSource,
    /// 组织。
    pub organization: Option<String>,
    /// 职位。
    pub title: Option<String>,
    /// 备注。
    pub notes: Option<String>,
    /// 是否 VIP。
    pub vip: bool,
    /// 是否软删除。
    pub is_deleted: bool,
    /// 同步/冲突版本号。
    pub rev: i64,
}

/// 联系人邮箱子记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactEmail {
    /// 邮箱记录 ID。
    pub id: ContactEmailId,
    /// 所属联系人。
    pub contact_id: ContactId,
    /// 邮箱地址。
    pub address: String,
    /// 邮箱类型。
    pub kind: ContactEmailKind,
    /// 是否主邮箱。
    pub is_primary: bool,
}

/// 联系人电话子记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactPhone {
    /// 电话记录 ID。
    pub id: ContactPhoneId,
    /// 所属联系人。
    pub contact_id: ContactId,
    /// 电话号码。
    pub number: String,
    /// 电话类型。
    pub kind: ContactPhoneKind,
}

/// 联系人与子记录聚合。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactRecord {
    /// 主记录。
    pub contact: Contact,
    /// 邮箱列表。
    pub emails: Vec<ContactEmail>,
    /// 电话列表。
    pub phones: Vec<ContactPhone>,
}

/// 撰写收件人自动补全候选。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactAutocompleteSuggestion {
    /// 已保存联系人 ID；历史裸地址为空。
    pub contact_id: Option<ContactId>,
    /// 显示名。
    pub display_name: Option<String>,
    /// 邮箱地址。
    pub address: String,
    /// 联系人来源；历史裸地址为空。
    pub source: Option<ContactSource>,
    /// 是否 VIP 联系人。
    pub vip: bool,
    /// 是否仅来自历史地址、尚未保存。
    pub unsaved: bool,
    /// 本地历史往来次数。
    pub history_count: u32,
    /// 最近一次本地往来时间。
    pub last_seen_at: Option<String>,
}

/// 联系人分组。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactGroup {
    /// 分组 ID。
    pub id: ContactGroupId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 分组名称。
    pub name: String,
    /// 可选颜色。
    pub color: Option<String>,
    /// 排序值。
    pub sort_order: i64,
    /// 同步/冲突版本号。
    pub rev: i64,
}

/// 联系人分组成员关系。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactGroupMember {
    /// 分组 ID。
    pub group_id: ContactGroupId,
    /// 联系人 ID。
    pub contact_id: ContactId,
}

/// 分组群发展开结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactGroupExpansion {
    /// 分组 ID。
    pub group_id: ContactGroupId,
    /// 展开的收件人邮箱。
    pub recipients: Vec<EmailAddress>,
    /// 是否超过阈值，需要二次确认。
    pub requires_confirmation: bool,
    /// 因联系人软删除而跳过的成员数。
    pub skipped_deleted_count: u32,
    /// 因邮箱重复而去重的数量。
    pub deduplicated_count: u32,
}

/// 联系人批量导入结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactImportResult {
    /// 成功导入或更新的联系人数量。
    pub imported_count: u32,
    /// 本轮新建的联系人 ID，供精确撤销导入使用。
    pub imported_ids: Vec<ContactId>,
    /// 因与本地联系人冲突而跳过的数量。
    pub skipped_conflict_count: u32,
    /// 失败数量。
    pub failed_count: u32,
    /// 失败原因。
    pub failures: Vec<String>,
}
