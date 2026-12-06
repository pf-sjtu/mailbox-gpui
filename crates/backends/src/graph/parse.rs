use super::*;

/// 构造已读/标星 PATCH 体。
#[must_use]
pub fn build_flag_patch(is_read: Option<bool>, flagged: Option<bool>) -> Value {
    let mut patch = serde_json::Map::new();
    if let Some(is_read) = is_read {
        patch.insert("isRead".to_owned(), Value::Bool(is_read));
    }
    if let Some(flagged) = flagged {
        let status = if flagged { "flagged" } else { "notFlagged" };
        patch.insert("flag".to_owned(), json!({ "flagStatus": status }));
    }
    Value::Object(patch)
}

/// 解析 `/me/mailFolders` 响应为本地文件夹列表。
///
/// # Errors
///
/// 当响应缺少 `value` 数组时返回协议错误。
pub fn parse_folders(account_id: AccountId, value: &Value) -> AppResult<Vec<Folder>> {
    let items = value
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("GRAPH_FOLDERS_INVALID", "missing value array"))?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let remote_id = item.get("id").and_then(Value::as_str)?;
            let name = item
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(remote_id)
                .to_owned();
            Some(Folder {
                id: graph_folder_id(account_id, remote_id),
                account_id,
                name: name.clone(),
                path: remote_id.to_owned(),
                special_use: item
                    .get("wellKnownName")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .map_or_else(
                        || mailbox_core::well_known_folder_role(remote_id),
                        |name| {
                            mailbox_core::well_known_folder_role(name).or(Some(SpecialUse::System))
                        },
                    ),
                subscribed: true,
                parent_id: None,
            })
        })
        .collect())
}

/// 解析 `/messages` 响应为信封列表。
///
/// # Errors
///
/// 当响应缺少 `value` 数组时返回协议错误。
pub fn parse_messages(
    account_id: AccountId,
    folder_id: FolderId,
    value: &Value,
) -> AppResult<Vec<MessageEnvelope>> {
    let items = value
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("GRAPH_MESSAGES_INVALID", "missing value array"))?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let remote_id = item.get("id").and_then(Value::as_str)?;
            let from = item.pointer("/from/emailAddress").map_or_else(
                || EmailAddress {
                    display_name: None,
                    address: String::new(),
                },
                |addr| EmailAddress {
                    display_name: addr
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned),
                    address: addr
                        .get("address")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                },
            );
            Some(MessageEnvelope {
                id: graph_message_id(account_id, remote_id),
                account_id,
                folder_id,
                from,
                subject: item
                    .get("subject")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                snippet: item
                    .get("bodyPreview")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                seen: item.get("isRead").and_then(Value::as_bool).unwrap_or(false),
                flagged: item
                    .pointer("/flag/flagStatus")
                    .and_then(Value::as_str)
                    .is_some_and(|status| status.eq_ignore_ascii_case("flagged")),
                pinned: false,
                has_attachment: item
                    .get("hasAttachments")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                date_epoch: item
                    .get("receivedDateTime")
                    .and_then(Value::as_str)
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .map(|value| value.timestamp())
                    .or_else(|| {
                        item.get("internetMessageHeaders")?
                            .as_array()?
                            .iter()
                            .find_map(|header| {
                                let name = header.get("name")?.as_str()?;
                                if name.eq_ignore_ascii_case("date") {
                                    crate::imap::rfc2822_date_epoch(header.get("value")?.as_str()?)
                                } else {
                                    None
                                }
                            })
                    }),
                thread_id: None,
                rfc_message_id: None,
                in_reply_to: None,
                snoozed_until_epoch: None,
                category_bucket: None,
                sub_kind: None,
                extracted_code: None,
                is_vip: false,
            })
        })
        .collect())
}

/// 把出站草稿转为 Graph `sendMail` 的 `message` JSON。
#[must_use]
pub fn outbound_to_graph_message(message: &crate::OutboundMessage) -> Value {
    let recipients = |addrs: &[EmailAddress]| {
        addrs
            .iter()
            .map(|addr| {
                json!({
                    "emailAddress": {
                        "name": addr.display_name.clone().unwrap_or_default(),
                        "address": addr.address
                    }
                })
            })
            .collect::<Vec<_>>()
    };
    let (content_type, content) = message.html_body.as_ref().map_or_else(
        || ("Text", message.text_body.clone()),
        |html| ("HTML", html.clone()),
    );
    json!({
        "subject": message.subject,
        "body": { "contentType": content_type, "content": content },
        "toRecipients": recipients(&message.to),
        "ccRecipients": recipients(&message.cc),
        "bccRecipients": recipients(&message.bcc),
    })
}
