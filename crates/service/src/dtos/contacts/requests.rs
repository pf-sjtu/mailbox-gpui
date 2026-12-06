use super::*;

/// 收件人加密能力请求参数。
#[derive(Debug, Deserialize)]
pub struct RecipientCryptoCapabilityRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 邮件地址。
    pub email: String,
}

/// 联系人列表请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactListRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 是否包含已删除。
    pub include_deleted: Option<bool>,
}

/// 联系人新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 联系人标识。
    pub contact_id: Option<String>,
    /// 显示名称。
    pub display_name: String,
    /// 姓氏。
    pub family_name: Option<String>,
    /// 名字。
    pub given_name: Option<String>,
    /// 排序密钥。
    pub sort_key: Option<String>,
    /// 来源。
    pub source: Option<String>,
    /// 机构。
    pub organization: Option<String>,
    /// 标题。
    pub title: Option<String>,
    /// 附注。
    pub notes: Option<String>,
    /// 是否VIP。
    pub vip: Option<bool>,
    /// 邮件地址列表。
    pub emails: Vec<ContactEmailDto>,
    /// 电话。
    pub phones: Vec<ContactPhoneDto>,
}

/// 联系人标识请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactIdRequestDto {
    /// 联系人标识。
    pub contact_id: String,
}

/// 联系人添加发件人请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactAddSenderRequestDto {
    /// 邮件标识。
    pub message_id: String,
}

/// 收件人自动补全请求参数。
#[derive(Debug, Deserialize)]
pub struct RecipientAutocompleteRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 查询。
    pub query: String,
    /// 上限。
    pub limit: Option<u32>,
}

/// 联系人分组列表请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactGroupListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 联系人分组新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactGroupUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 分组标识。
    pub group_id: Option<String>,
    /// 名称。
    pub name: String,
    /// 颜色。
    pub color: Option<String>,
    /// 排序顺序。
    pub sort_order: Option<i64>,
}

/// 联系人分组标识请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactGroupIdRequestDto {
    /// 分组标识。
    pub group_id: String,
}

/// 联系人分组成员请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactGroupMembersRequestDto {
    /// 分组标识。
    pub group_id: String,
    /// 联系人标识列表。
    pub contact_ids: Vec<String>,
}

/// 联系人分组展开请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactGroupExpandRequestDto {
    /// 分组标识。
    pub group_id: String,
    /// 确认阈值。
    pub confirmation_threshold: Option<u32>,
}

/// 联系人企业导入请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactEnterpriseImportRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 联系人。
    pub contacts: Vec<ContactUpsertRequestDto>,
}

/// 联系人vCard导入请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactVcardImportRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// vCard。
    pub vcard: String,
}

/// 联系人vCard导出请求参数。
#[derive(Debug, Deserialize)]
pub struct ContactVcardExportRequestDto {
    /// 联系人标识列表。
    pub contact_ids: Vec<String>,
}

impl ContactUpsertRequestDto {
    pub(crate) fn into_record(self) -> Result<ContactRecord, String> {
        let account_id = Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?;
        let contact_id = self
            .contact_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_else(Uuid::new_v4);
        let display_name = self.display_name;
        let sort_key = self
            .sort_key
            .unwrap_or_else(|| display_name.trim().to_ascii_lowercase());
        Ok(ContactRecord {
            contact: Contact {
                id: contact_id,
                account_id,
                display_name,
                family_name: self.family_name,
                given_name: self.given_name,
                sort_key,
                source: self
                    .source
                    .as_deref()
                    .map(parse_contact_source)
                    .transpose()?
                    .unwrap_or(ContactSource::Manual),
                organization: self.organization,
                title: self.title,
                notes: self.notes,
                vip: self.vip.unwrap_or(false),
                is_deleted: false,
                rev: 1,
            },
            emails: self
                .emails
                .into_iter()
                .map(|email| email.into_contact_email(contact_id))
                .collect::<Result<Vec<_>, _>>()?,
            phones: self
                .phones
                .into_iter()
                .map(|phone| phone.into_contact_phone(contact_id))
                .collect::<Result<Vec<_>, _>>()?,
        })
    }
}

impl ContactGroupUpsertRequestDto {
    pub(crate) fn into_group(self) -> Result<ContactGroup, String> {
        Ok(ContactGroup {
            id: self
                .group_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            name: self.name,
            color: self.color,
            sort_order: self.sort_order.unwrap_or(0),
            rev: 1,
        })
    }
}

impl ContactGroupMembersRequestDto {
    pub(crate) fn into_members(self, group_id: Uuid) -> Result<Vec<ContactGroupMember>, String> {
        self.contact_ids
            .into_iter()
            .map(|contact_id| {
                Ok(ContactGroupMember {
                    group_id,
                    contact_id: Uuid::parse_str(&contact_id).map_err(|error| error.to_string())?,
                })
            })
            .collect()
    }
}
