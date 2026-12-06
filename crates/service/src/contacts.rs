//! 联系人、联系人分组与自动补全的 应用命令。
//!
//! 从 main.rs 拆出，降低单文件体量；命令经 crate root 重导出。

#[allow(clippy::wildcard_imports)]
use crate::*;
use uuid::Uuid;

/// 联系人分页请求参数。
#[derive(Deserialize)]
pub struct ContactPageRequest {
    /// 账户标识。
    pub account_id: Uuid,
    /// 分组标识。
    pub group_id: Option<Uuid>,
    /// 查询。
    pub query: String,
    /// 偏移量。
    pub offset: u32,
    /// 上限。
    pub limit: u32,
}

/// 联系人分页。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn contact_page(request: ContactPageRequest) -> Result<Vec<ContactDto>, String> {
    crate::require_app_unlocked()?;
    with_db_read(move |store| {
        Ok(store
            .list_contact_page(
                request.account_id,
                request.group_id,
                &request.query,
                request.limit,
                request.offset,
            )?
            .into_iter()
            .map(ContactDto::from_record)
            .collect())
    })
}

/// 联系人导入撤销请求参数。
#[derive(Deserialize)]
pub struct ContactImportUndoRequest {
    /// 账户标识。
    pub account_id: Uuid,
    /// 联系人标识列表。
    pub contact_ids: Vec<Uuid>,
}

/// 联系人导入撤销。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn contact_import_undo(request: ContactImportUndoRequest) -> Result<usize, String> {
    crate::require_app_unlocked()?;
    with_db_write(move |store| store.undo_vcard_import(request.account_id, &request.contact_ids))
}

/// 列出联系人。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_list(request: ContactListRequestDto) -> Result<Vec<ContactDto>, String> {
    let ContactListRequestDto {
        account_id,
        include_deleted,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .list_contacts(account_id, include_deleted.unwrap_or(false))?
            .into_iter()
            .map(ContactDto::from_record)
            .collect())
    })
}

/// 新增或更新联系人。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_upsert(request: ContactUpsertRequestDto) -> Result<ContactDto, String> {
    let record = request.into_record()?;
    let contact_id = record.contact.id;
    with_db_write(move |store| {
        store.upsert_contact(&record)?;
        Ok(ContactDto::from_record(store.contact_by_id(contact_id)?))
    })
}

/// 删除联系人。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_delete(request: ContactIdRequestDto) -> Result<(), String> {
    let ContactIdRequestDto { contact_id } = request;
    let contact_id = Uuid::parse_str(&contact_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| store.soft_delete_contact(contact_id))
}

/// 恢复联系人。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_restore(request: ContactIdRequestDto) -> Result<ContactDto, String> {
    let ContactIdRequestDto { contact_id } = request;
    let contact_id = Uuid::parse_str(&contact_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        store.restore_contact(contact_id)?;
        Ok(ContactDto::from_record(store.contact_by_id(contact_id)?))
    })
}

/// 联系人添加发件人从邮件创建。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_add_sender_from_message(
    request: ContactAddSenderRequestDto,
) -> Result<ContactDto, String> {
    let ContactAddSenderRequestDto { message_id } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        Ok(ContactDto::from_record(
            store.add_sender_as_contact(message_id)?,
        ))
    })
}

/// 将阅读器中选中的邮箱地址保存到当前账户。
///
/// # Errors
///
/// 应用锁定、账户受限、邮箱非法或底层操作失败。
pub fn contact_add_address(
    account: Uuid,
    address: mailbox_core::EmailAddress,
) -> Result<ContactDto, String> {
    crate::require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        crate::message::require_account_server_write(store, &config, account)
            .map_err(|error| AppError::validation("CONTACT_ACCOUNT_READ_ONLY", error))?;
        Ok(ContactDto::from_record(
            store.add_email_address_as_contact(account, &address)?,
        ))
    })
}

/// 收件人自动补全。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn recipient_autocomplete(
    request: RecipientAutocompleteRequestDto,
) -> Result<Vec<RecipientAutocompleteSuggestionDto>, String> {
    let RecipientAutocompleteRequestDto {
        account_id,
        query,
        limit,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .autocomplete_recipients(account_id, &query, limit.unwrap_or(8))?
            .into_iter()
            .map(RecipientAutocompleteSuggestionDto::from_suggestion)
            .collect())
    })
}

/// 列出联系人分组。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_group_list(
    request: ContactGroupListRequestDto,
) -> Result<Vec<ContactGroupDto>, String> {
    let ContactGroupListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .list_contact_groups(account_id)?
            .into_iter()
            .map(ContactGroupDto::from_group)
            .collect())
    })
}

/// 新增或更新联系人分组。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_group_upsert(
    request: ContactGroupUpsertRequestDto,
) -> Result<ContactGroupDto, String> {
    let group = request.into_group()?;
    with_db_write(move |store| {
        store.upsert_contact_group(&group)?;
        Ok(ContactGroupDto::from_group(group))
    })
}

/// 删除联系人分组。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_group_delete(request: ContactGroupIdRequestDto) -> Result<(), String> {
    let ContactGroupIdRequestDto { group_id } = request;
    let group_id = Uuid::parse_str(&group_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| store.delete_contact_group(group_id))
}

/// 联系人分组设置成员。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_group_set_members(
    request: ContactGroupMembersRequestDto,
) -> Result<Vec<ContactGroupMemberDto>, String> {
    let group_id = Uuid::parse_str(&request.group_id).map_err(|error| error.to_string())?;
    let members = request.into_members(group_id)?;
    with_db_write(move |store| {
        store.set_contact_group_members(group_id, &members)?;
        Ok(members
            .iter()
            .map(ContactGroupMemberDto::from_member)
            .collect())
    })
}

/// 将联系人追加到同账户分组，保留当前的其他成员。
///
/// # Errors
///
/// 应用锁定、账户不可写、分组归属不符或联系人已删除。
pub fn contact_group_add_member(account: Uuid, group: Uuid, contact: Uuid) -> Result<(), String> {
    crate::require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        crate::message::require_account_server_write(store, &config, account)
            .map_err(|error| AppError::validation("CONTACT_ACCOUNT_READ_ONLY", error))?;
        let record = store.contact_by_id(contact)?;
        if record.contact.account_id != account
            || record.contact.is_deleted
            || !store
                .list_contact_groups(account)?
                .iter()
                .any(|entry| entry.id == group)
        {
            return Err(AppError::validation(
                "CONTACT_GROUP_SCOPE",
                "Contact or group no longer belongs to this account",
            ));
        }
        let mut members = store.list_contact_group_members(group)?;
        if !members.iter().any(|member| member.contact_id == contact) {
            members.push(mailbox_core::ContactGroupMember {
                group_id: group,
                contact_id: contact,
            });
            store.set_contact_group_members(group, &members)?;
        }
        Ok(())
    })
}

/// 联系人分组成员。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_group_members(
    request: ContactGroupIdRequestDto,
) -> Result<Vec<ContactGroupMemberDto>, String> {
    let ContactGroupIdRequestDto { group_id } = request;
    let group_id = Uuid::parse_str(&group_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .list_contact_group_members(group_id)?
            .iter()
            .map(ContactGroupMemberDto::from_member)
            .collect())
    })
}

/// 展开联系人分组。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_group_expand(
    request: ContactGroupExpandRequestDto,
) -> Result<ContactGroupExpansionDto, String> {
    let ContactGroupExpandRequestDto {
        group_id,
        confirmation_threshold,
    } = request;
    let group_id = Uuid::parse_str(&group_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(ContactGroupExpansionDto::from_expansion(
            store
                .expand_contact_group_recipients(group_id, confirmation_threshold.unwrap_or(50))?,
        ))
    })
}

/// 联系人企业导入。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_enterprise_import(
    request: ContactEnterpriseImportRequestDto,
) -> Result<ContactImportResultDto, String> {
    let ContactEnterpriseImportRequestDto {
        account_id,
        contacts,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let records = contacts
        .into_iter()
        .map(ContactUpsertRequestDto::into_record)
        .collect::<Result<Vec<_>, _>>()?;
    with_db_write(move |store| {
        Ok(ContactImportResultDto::from_result(
            store.import_enterprise_contacts(account_id, &records)?,
        ))
    })
}

/// 联系人vCard导入。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_vcard_import(
    request: ContactVcardImportRequestDto,
) -> Result<ContactImportResultDto, String> {
    let ContactVcardImportRequestDto { account_id, vcard } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        Ok(ContactImportResultDto::from_result(
            store.import_vcard_contacts(account_id, &vcard)?,
        ))
    })
}

/// 联系人vCard导出。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn contact_vcard_export(
    request: ContactVcardExportRequestDto,
) -> Result<ContactVcardExportDto, String> {
    let contact_ids = request
        .contact_ids
        .into_iter()
        .map(|contact_id| Uuid::parse_str(&contact_id).map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    with_db_read(move |store| {
        Ok(ContactVcardExportDto {
            vcard: store.export_vcard_contacts(&contact_ids)?,
        })
    })
}

// === 以下 helper 函数从 main.rs 迁入 ===

pub(crate) fn parse_contact_source(value: &str) -> Result<ContactSource, String> {
    match value {
        "manual" => Ok(ContactSource::Manual),
        "imported" => Ok(ContactSource::Imported),
        "auto_from_mail" => Ok(ContactSource::AutoFromMail),
        "enterprise" => Ok(ContactSource::Enterprise),
        other => Err(format!("unknown contact source: {other}")),
    }
}

pub(crate) fn parse_contact_email_kind(value: &str) -> Result<ContactEmailKind, String> {
    match value {
        "work" => Ok(ContactEmailKind::Work),
        "home" => Ok(ContactEmailKind::Home),
        "other" => Ok(ContactEmailKind::Other),
        other => Err(format!("unknown contact email kind: {other}")),
    }
}

pub(crate) fn parse_contact_phone_kind(value: &str) -> Result<ContactPhoneKind, String> {
    match value {
        "work" => Ok(ContactPhoneKind::Work),
        "home" => Ok(ContactPhoneKind::Home),
        "mobile" => Ok(ContactPhoneKind::Mobile),
        "other" => Ok(ContactPhoneKind::Other),
        other => Err(format!("unknown contact phone kind: {other}")),
    }
}

pub(crate) fn source_as_str(source: ConfigResolutionSource) -> &'static str {
    match source {
        ConfigResolutionSource::ManualOverride => "manual_override",
        ConfigResolutionSource::BuiltinProvider => "builtin_provider",
        ConfigResolutionSource::MozillaAutoconfig => "mozilla_autoconfig",
        ConfigResolutionSource::DnsSrv => "dns_srv",
        ConfigResolutionSource::MicrosoftAutodiscover => "microsoft_autodiscover",
    }
}
