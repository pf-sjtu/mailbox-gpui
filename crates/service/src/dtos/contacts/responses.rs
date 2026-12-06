use super::*;

/// 联系人邮件地址数据。
#[derive(Debug, Serialize, Deserialize)]
pub struct ContactEmailDto {
    /// 邮件地址标识。
    pub email_id: Option<String>,
    /// 地址。
    pub address: String,
    /// 类型。
    pub kind: String,
    /// 是否主要。
    pub is_primary: bool,
}

/// 联系人电话数据。
#[derive(Debug, Serialize, Deserialize)]
pub struct ContactPhoneDto {
    /// 电话标识。
    pub phone_id: Option<String>,
    /// `number`。
    pub number: String,
    /// 类型。
    pub kind: String,
}

/// 联系人数据。
#[derive(Debug, Serialize)]
pub struct ContactDto {
    /// 联系人标识。
    pub contact_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 显示名称。
    pub display_name: String,
    /// 姓氏。
    pub family_name: Option<String>,
    /// 名字。
    pub given_name: Option<String>,
    /// 排序密钥。
    pub sort_key: String,
    /// 来源。
    pub source: String,
    /// 机构。
    pub organization: Option<String>,
    /// 标题。
    pub title: Option<String>,
    /// 附注。
    pub notes: Option<String>,
    /// 是否VIP。
    pub vip: bool,
    /// 是否已删除。
    pub is_deleted: bool,
    /// 修订版本。
    pub rev: i64,
    /// 邮件地址列表。
    pub emails: Vec<ContactEmailDto>,
    /// 电话。
    pub phones: Vec<ContactPhoneDto>,
}

/// 收件人自动补全建议数据。
#[derive(Debug, Serialize)]
pub struct RecipientAutocompleteSuggestionDto {
    /// 联系人标识。
    pub contact_id: Option<String>,
    /// 显示名称。
    pub display_name: Option<String>,
    /// 地址。
    pub address: String,
    /// 来源。
    pub source: Option<String>,
    /// 是否VIP。
    pub vip: bool,
    /// 是否未保存。
    pub unsaved: bool,
    /// 历史数量。
    pub history_count: u32,
    /// 最近已读。
    pub last_seen_at: Option<String>,
}

/// 联系人分组数据。
#[derive(Debug, Serialize)]
pub struct ContactGroupDto {
    /// 分组标识。
    pub group_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 名称。
    pub name: String,
    /// 颜色。
    pub color: Option<String>,
    /// 排序顺序。
    pub sort_order: i64,
    /// 修订版本。
    pub rev: i64,
}

/// 联系人分组成员数据。
#[derive(Debug, Serialize)]
pub struct ContactGroupMemberDto {
    /// 分组标识。
    pub group_id: String,
    /// 联系人标识。
    pub contact_id: String,
}

/// 联系人分组展开结果数据。
#[derive(Debug, Serialize)]
pub struct ContactGroupExpansionDto {
    /// 分组标识。
    pub group_id: String,
    /// 收件人列表。
    pub recipients: Vec<ComposeAddressDto>,
    /// 是否需要确认。
    pub requires_confirmation: bool,
    /// 已跳过已删除数量。
    pub skipped_deleted_count: u32,
    /// `deduplicated`数量。
    pub deduplicated_count: u32,
}

/// 联系人导入结果。
#[derive(Debug, Serialize)]
pub struct ContactImportResultDto {
    /// 已导入数量。
    pub imported_count: u32,
    /// 已导入标识列表。
    pub imported_ids: Vec<String>,
    /// 已跳过冲突数量。
    pub skipped_conflict_count: u32,
    /// 失败数量。
    pub failed_count: u32,
    /// 失败项。
    pub failures: Vec<String>,
}

/// 联系人vCard导出数据。
#[derive(Debug, Serialize)]
pub struct ContactVcardExportDto {
    /// vCard。
    pub vcard: String,
}

impl ContactEmailDto {
    pub(crate) fn into_contact_email(self, contact_id: Uuid) -> Result<ContactEmail, String> {
        Ok(ContactEmail {
            id: self
                .email_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            contact_id,
            address: self.address,
            kind: parse_contact_email_kind(&self.kind)?,
            is_primary: self.is_primary,
        })
    }

    pub(crate) fn from_email(email: ContactEmail) -> Self {
        Self {
            email_id: Some(email.id.to_string()),
            address: email.address,
            kind: email.kind.as_str().to_owned(),
            is_primary: email.is_primary,
        }
    }
}

impl ContactPhoneDto {
    pub(crate) fn into_contact_phone(self, contact_id: Uuid) -> Result<ContactPhone, String> {
        Ok(ContactPhone {
            id: self
                .phone_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            contact_id,
            number: self.number,
            kind: parse_contact_phone_kind(&self.kind)?,
        })
    }

    pub(crate) fn from_phone(phone: ContactPhone) -> Self {
        Self {
            phone_id: Some(phone.id.to_string()),
            number: phone.number,
            kind: phone.kind.as_str().to_owned(),
        }
    }
}

impl ContactDto {
    pub(crate) fn from_record(record: ContactRecord) -> Self {
        Self {
            contact_id: record.contact.id.to_string(),
            account_id: record.contact.account_id.to_string(),
            display_name: record.contact.display_name,
            family_name: record.contact.family_name,
            given_name: record.contact.given_name,
            sort_key: record.contact.sort_key,
            source: record.contact.source.as_str().to_owned(),
            organization: record.contact.organization,
            title: record.contact.title,
            notes: record.contact.notes,
            vip: record.contact.vip,
            is_deleted: record.contact.is_deleted,
            rev: record.contact.rev,
            emails: record
                .emails
                .into_iter()
                .map(ContactEmailDto::from_email)
                .collect(),
            phones: record
                .phones
                .into_iter()
                .map(ContactPhoneDto::from_phone)
                .collect(),
        }
    }
}

impl RecipientAutocompleteSuggestionDto {
    pub(crate) fn from_suggestion(suggestion: ContactAutocompleteSuggestion) -> Self {
        Self {
            contact_id: suggestion.contact_id.map(|id| id.to_string()),
            display_name: suggestion.display_name,
            address: suggestion.address,
            source: suggestion.source.map(|source| source.as_str().to_owned()),
            vip: suggestion.vip,
            unsaved: suggestion.unsaved,
            history_count: suggestion.history_count,
            last_seen_at: suggestion.last_seen_at,
        }
    }
}

impl ContactGroupDto {
    pub(crate) fn from_group(group: ContactGroup) -> Self {
        Self {
            group_id: group.id.to_string(),
            account_id: group.account_id.to_string(),
            name: group.name,
            color: group.color,
            sort_order: group.sort_order,
            rev: group.rev,
        }
    }
}

impl ContactGroupMemberDto {
    pub(crate) fn from_member(member: &ContactGroupMember) -> Self {
        Self {
            group_id: member.group_id.to_string(),
            contact_id: member.contact_id.to_string(),
        }
    }
}

impl ContactGroupExpansionDto {
    pub(crate) fn from_expansion(expansion: ContactGroupExpansion) -> Self {
        Self {
            group_id: expansion.group_id.to_string(),
            recipients: expansion
                .recipients
                .into_iter()
                .map(ComposeAddressDto::from_email)
                .collect(),
            requires_confirmation: expansion.requires_confirmation,
            skipped_deleted_count: expansion.skipped_deleted_count,
            deduplicated_count: expansion.deduplicated_count,
        }
    }
}

impl ContactImportResultDto {
    pub(crate) fn from_result(result: ContactImportResult) -> Self {
        Self {
            imported_count: result.imported_count,
            imported_ids: result
                .imported_ids
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
            skipped_conflict_count: result.skipped_conflict_count,
            failed_count: result.failed_count,
            failures: result.failures,
        }
    }
}
