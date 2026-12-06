use super::*;

pub(crate) fn parse_mailbox(value: &Value) -> AppResult<JmapMailbox> {
    Ok(JmapMailbox {
        id: required_string(value, "id", "JMAP_MAILBOX_INVALID")?,
        name: required_string(value, "name", "JMAP_MAILBOX_INVALID")?,
        parent_id: value
            .get("parentId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        role: value
            .get("role")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        sort_order: value
            .get("sortOrder")
            .and_then(Value::as_u64)
            .and_then(|raw| u32::try_from(raw).ok())
            .unwrap_or(0),
    })
}

pub(crate) fn parse_email(value: &Value) -> AppResult<JmapEmail> {
    Ok(JmapEmail {
        date_epoch: ["receivedAt", "sentAt"].iter().find_map(|key| {
            value
                .get(key)?
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .map(|value| value.timestamp())
        }),
        id: required_string(value, "id", "JMAP_EMAIL_INVALID")?,
        mailbox_ids: value
            .get("mailboxIds")
            .and_then(Value::as_object)
            .map(|object| object.keys().cloned().collect())
            .unwrap_or_default(),
        keywords: value
            .get("keywords")
            .and_then(Value::as_object)
            .map(|object| object.keys().cloned().collect())
            .unwrap_or_default(),
        from: parse_jmap_from(value.get("from")),
        subject: value
            .get("subject")
            .and_then(Value::as_str)
            .filter(|subject| !subject.trim().is_empty())
            .unwrap_or("(no subject)")
            .to_owned(),
        preview: value
            .get("preview")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        has_attachment: value
            .get("hasAttachment")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        message_ids: parse_rfc_array(value, "messageId")?,
        in_reply_to: parse_rfc_array(value, "inReplyTo")?,
        references: parse_rfc_array(value, "references")?,
    })
}

fn parse_rfc_array(value: &Value, key: &str) -> AppResult<Option<Vec<String>>> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(values)) => values
            .iter()
            .map(|v| {
                v.as_str().map(str::to_owned).ok_or_else(|| {
                    protocol_error(
                        "JMAP_INVALID_EMAIL_HEADER",
                        "RFC header arrays must contain strings",
                    )
                })
            })
            .collect::<AppResult<Vec<_>>>()
            .map(Some),
        Some(_) => Err(protocol_error(
            "JMAP_INVALID_EMAIL_HEADER",
            "RFC header must be an array or null",
        )),
    }
}

pub(crate) fn parse_jmap_from(value: Option<&Value>) -> Option<EmailAddress> {
    let first = value?.as_array()?.first()?;
    let email = first.get("email")?.as_str()?.to_owned();
    Some(EmailAddress {
        display_name: first
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .map(ToOwned::to_owned),
        address: email,
    })
}

pub(crate) fn string_array(value: &Value, field: &str, code: &str) -> AppResult<Vec<String>> {
    value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error(code, format!("missing {field}")))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(ToOwned::to_owned)
                .ok_or_else(|| protocol_error(code, format!("{field} item is not a string")))
        })
        .collect()
}

pub(crate) fn required_string(value: &Value, field: &str, code: &str) -> AppResult<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| protocol_error(code, format!("missing {field}")))
}

/// 把 JMAP `Mailbox` 映射为本地 `Folder`，文件夹 ID 由账户 + mailbox id 稳定派生。
#[must_use]
pub fn jmap_mailbox_to_folder(account_id: AccountId, mailbox: &JmapMailbox) -> Folder {
    Folder {
        id: jmap_folder_id(account_id, &mailbox.id),
        account_id,
        name: mailbox.name.clone(),
        path: mailbox_path(mailbox),
        special_use: mailbox.role.as_deref().and_then(jmap_role_special_use),
        subscribed: true,
        parent_id: None,
    }
}

/// 把 JMAP `Email` 映射为本地 `MessageEnvelope`，消息 ID 由账户 + email id 稳定派生。
#[must_use]
pub fn jmap_email_to_envelope(
    account_id: AccountId,
    folder_id: FolderId,
    email: &JmapEmail,
) -> MessageEnvelope {
    MessageEnvelope {
        id: jmap_message_id(account_id, &email.id),
        account_id,
        folder_id,
        from: email.from.clone().unwrap_or_else(|| EmailAddress {
            display_name: None,
            address: String::new(),
        }),
        subject: email.subject.clone(),
        snippet: email.preview.clone(),
        seen: email
            .keywords
            .iter()
            .any(|keyword| matches!(keyword.as_str(), "$seen" | "seen")),
        flagged: email
            .keywords
            .iter()
            .any(|keyword| matches!(keyword.as_str(), "$flagged" | "flagged")),
        pinned: false,
        has_attachment: email.has_attachment,
        date_epoch: email.date_epoch,
        thread_id: None,
        rfc_message_id: email
            .message_ids
            .as_ref()
            .and_then(|ids| ids.first())
            .and_then(|id| super::types::format_rfc_ids(Some(std::slice::from_ref(id)))),
        in_reply_to: super::types::format_rfc_ids(email.in_reply_to.as_deref()),
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

pub(crate) fn mailbox_path(mailbox: &JmapMailbox) -> String {
    mailbox.role.as_ref().map_or_else(
        || mailbox.name.clone(),
        |role| format!("{role}:{}", mailbox.id),
    )
}

pub(crate) fn jmap_role_special_use(role: &str) -> Option<mailbox_core::SpecialUse> {
    match role.to_ascii_lowercase().as_str() {
        "inbox" => Some(mailbox_core::SpecialUse::Inbox),
        "sent" => Some(mailbox_core::SpecialUse::Sent),
        "drafts" => Some(mailbox_core::SpecialUse::Drafts),
        "trash" => Some(mailbox_core::SpecialUse::Trash),
        "junk" => Some(mailbox_core::SpecialUse::Junk),
        "archive" => Some(mailbox_core::SpecialUse::Archive),
        _ => None,
    }
}

/// 由账户 + JMAP mailbox id 稳定派生本地 `FolderId`（确定性 `UUIDv5`）。
#[must_use]
pub fn jmap_folder_id(account_id: AccountId, mailbox_id: &str) -> FolderId {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("mailbox:jmap:{account_id}:mailbox:{mailbox_id}").as_bytes(),
    )
}

/// 由账户 + JMAP email id 稳定派生本地 `MessageId`（确定性 `UUIDv5`）。
#[must_use]
pub fn jmap_message_id(account_id: AccountId, email_id: &str) -> MessageId {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("mailbox:jmap:{account_id}:email:{email_id}").as_bytes(),
    )
}
