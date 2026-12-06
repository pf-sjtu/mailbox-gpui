use super::*;

/// 解析 `CreateItem` 发信响应：`ResponseClass=Error` 则失败。
///
/// # Errors
///
/// 服务端返回错误类响应时返回网络错误。
pub fn parse_create_item_send_response(xml: &str) -> AppResult<()> {
    if xml.contains("ResponseClass=\"Error\"") || xml.contains("ResponseClass='Error'") {
        let detail = extract_ews_error_text(xml).unwrap_or_else(|| xml.chars().take(400).collect());
        return Err(network_error("EWS_SEND_FAILED", detail));
    }
    if xml.contains("CreateItemResponse")
        || xml.contains("ResponseClass=\"Success\"")
        || xml.contains("ResponseClass='Success'")
        || xml.contains("NoError")
    {
        return Ok(());
    }
    Err(network_error(
        "EWS_SEND_RESPONSE_UNRECOGNIZED",
        xml.chars().take(400).collect::<String>(),
    ))
}

/// 解析 identity-only `GetItem` 响应。
///
/// # Errors
///
/// XML、服务端错误或缺失稳定身份字段时返回错误。
pub fn parse_get_item_identity_response(xml: &str) -> AppResult<EwsItemIdentity> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;
    if xml.contains("ErrorItemNotFound") || xml.contains("ErrorInvalidId") {
        return Err(AppError::NotFound {
            code: "EWS_ITEM_NOT_FOUND".to_owned(),
            message: "EWS GetItem could not find the requested item".to_owned(),
        });
    }
    require_ews_success(xml, "EWS_GET_ITEM_FAILED")?;
    let mut reader = Reader::from_str(xml);
    let mut item_id = String::new();
    let mut change_key = String::new();
    let mut parent_folder_id = String::new();
    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Eof => break,
            Event::Start(tag) | Event::Empty(tag) => {
                let name = local_name(tag.name().as_ref());
                if name == "ItemId" || name == "ParentFolderId" {
                    for attr in tag.attributes().flatten() {
                        let key = local_name(attr.key.as_ref());
                        let value = xml_unescape(&String::from_utf8_lossy(&attr.value));
                        if name == "ItemId" && key == "Id" {
                            item_id = value;
                        } else if name == "ItemId" && key == "ChangeKey" {
                            change_key = value;
                        } else if name == "ParentFolderId" && key == "Id" {
                            parent_folder_id = value;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if item_id.is_empty() || parent_folder_id.is_empty() {
        return Err(AppError::NotFound {
            code: "EWS_ITEM_IDENTITY_MISSING".to_owned(),
            message: "EWS GetItem response omitted ItemId or ParentFolderId".to_owned(),
        });
    }
    Ok(EwsItemIdentity {
        item_id,
        change_key,
        parent_folder_id,
    })
}

/// 从 `GetItem` 响应解析正文。
///
/// # Errors
///
/// XML 解析失败时返回错误。
pub fn parse_get_item_body(xml: &str) -> AppResult<EwsBody> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut body_type = String::new();
    let mut body_text = String::new();
    let mut to = Vec::new();
    let mut cc = Vec::new();
    let mut reply_to = Vec::new();

    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Eof => break,
            Event::Start(tag) => {
                let name = local_name(tag.name().as_ref());
                // 必须带 BodyType，避免误匹配 SOAP 的 <soap:Body>
                if name == "Body" {
                    let mut found_type = None;
                    for attr in tag.attributes().flatten() {
                        if local_name(attr.key.as_ref()) == "BodyType" {
                            found_type = Some(xml_unescape(&String::from_utf8_lossy(&attr.value)));
                        }
                    }
                    let Some(bt) = found_type else {
                        continue;
                    };
                    body_type = bt;
                    // read_text 取 EWS Body 闭合前原始字节；xml10_content 解码实体后保留 HTML
                    let span = reader
                        .read_text(tag.name())
                        .map_err(|error| parse_error(error.to_string()))?;
                    let decoded = span
                        .xml10_content()
                        .map_err(|error| parse_error(error.to_string()))?;
                    // xml10_content 可能仍保留实体；再跑一轮常见实体还原
                    body_text = xml_unescape(&decoded);
                } else if matches!(name.as_str(), "ToRecipients" | "CcRecipients" | "ReplyTo") {
                    let target = match name.as_str() {
                        "ToRecipients" => &mut to,
                        "CcRecipients" => &mut cc,
                        _ => &mut reply_to,
                    };
                    let span = reader
                        .read_text(tag.name())
                        .map_err(|error| parse_error(error.to_string()))?;
                    let nested = span
                        .xml10_content()
                        .map_err(|error| parse_error(error.to_string()))?;
                    target.extend(parse_ews_reply_mailboxes(&nested)?);
                }
            }
            _ => {}
        }
    }

    if body_text.is_empty() {
        return Err(AppError::NotFound {
            code: "EWS_BODY_EMPTY".to_owned(),
            message: "EWS GetItem returned empty body".to_owned(),
        });
    }
    let is_html = body_type.eq_ignore_ascii_case("HTML");
    Ok(EwsBody {
        text: if is_html {
            String::new()
        } else {
            body_text.clone()
        },
        html: is_html.then_some(body_text.clone()),
        raw: body_text,
        to,
        cc,
        reply_to,
    })
}

pub(super) fn parse_ews_reply_mailboxes(xml: &str) -> AppResult<Vec<mailbox_core::EmailAddress>> {
    use quick_xml::{events::Event, reader::Reader};
    let mut reader = Reader::from_str(xml);
    let mut address = None;
    let mut display_name = None;
    let mut mailboxes = Vec::new();
    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Eof => break,
            Event::Start(tag) => {
                let key = local_name(tag.name().as_ref());
                if key == "Mailbox" {
                    address = None;
                    display_name = None;
                } else if key == "EmailAddress" || key == "Name" {
                    let value = reader
                        .read_text(tag.name())
                        .map_err(|error| parse_error(error.to_string()))?;
                    let value = xml_unescape(
                        &value
                            .xml10_content()
                            .map_err(|error| parse_error(error.to_string()))?,
                    );
                    if key == "EmailAddress" {
                        if value.contains('@')
                            && !value.chars().any(char::is_whitespace)
                            && !value.contains(['<', '>'])
                        {
                            address = Some(value);
                        }
                    } else {
                        display_name = Some(value);
                    }
                }
            }
            Event::End(tag) if local_name(tag.name().as_ref()) == "Mailbox" => {
                if let Some(address) = address.take() {
                    mailboxes.push(mailbox_core::EmailAddress {
                        address,
                        display_name: display_name.take(),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(mailboxes)
}

/// 解析 `MoveItem` 响应，返回新 `ItemId`。
///
/// # Errors
///
/// 服务端 Error 或缺少新 Id 时返回错误。
pub fn parse_move_item_response(xml: &str) -> AppResult<String> {
    require_ews_success(xml, "EWS_MOVE_ITEM_FAILED")?;
    let items = parse_items_response(xml)?;
    items
        .into_iter()
        .next()
        .map(|item| item.item_id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| network_error("EWS_MOVE_ITEM_ID_MISSING", "MoveItem returned no ItemId"))
}

/// 解析 `CopyItem` 响应，返回新 `ItemId`。
///
/// # Errors
///
/// 服务端 Error 或缺少新 Id 时返回错误。
pub fn parse_copy_item_response(xml: &str) -> AppResult<String> {
    require_ews_success(xml, "EWS_COPY_ITEM_FAILED")?;
    let items = parse_items_response(xml)?;
    items
        .into_iter()
        .next()
        .map(|item| item.item_id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| network_error("EWS_COPY_ITEM_ID_MISSING", "CopyItem returned no ItemId"))
}

/// 解析 `CreateItem SaveOnly` 响应，返回新 `ItemId`。
///
/// # Errors
///
/// 服务端 Error 或缺少新 Id 时返回错误。
pub fn parse_create_item_save_draft_response(xml: &str) -> AppResult<String> {
    require_ews_success(xml, "EWS_SAVE_DRAFT_FAILED")?;
    let items = parse_items_response(xml)?;
    items
        .into_iter()
        .next()
        .map(|item| item.item_id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            network_error(
                "EWS_SAVE_DRAFT_ID_MISSING",
                "CreateItem SaveOnly returned no ItemId",
            )
        })
}

/// 解析 `DeleteItem` 响应。
///
/// # Errors
///
/// 服务端 Error 且不是「已不存在」时返回错误。
pub fn parse_delete_item_response(xml: &str) -> AppResult<()> {
    if ews_response_item_missing(xml) {
        return Ok(());
    }
    require_ews_success(xml, "EWS_DELETE_ITEM_FAILED")
}

/// 从 `FindItem`/`GetItem` 响应 XML 提取邮件条目（按本地名匹配，忽略命名空间前缀）。
///
/// # Errors
///
/// 当 XML 解析失败时返回错误。
#[allow(clippy::too_many_lines, reason = "列表与同步使用同一 XML 事件状态机")]
pub fn parse_items_response(xml: &str) -> AppResult<Vec<EwsItem>> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    require_ews_success(xml, "EWS_FIND_ITEM_FAILED")?;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut items: Vec<EwsItem> = Vec::new();
    let mut current: Option<EwsItem> = None;
    let mut text_target: Option<&'static str> = None;
    let mut in_from = false;
    let mut depth = 0;
    let mut item_depth = 0;

    loop {
        match reader
            .read_event()
            .map_err(|error| parse_error(error.to_string()))?
        {
            Event::Eof => break,
            // Start 与 Empty(自闭合) 共用处理，但 `is_empty` 区分自闭合标签：
            // quick-xml 对 <t:From/> 只发 Empty、不发 End，若也置 in_from 会永真、
            // 把后续收件人 EmailAddress 误填成发件人。
            event @ (Event::Start(_) | Event::Empty(_)) => {
                let is_empty = matches!(event, Event::Empty(_));
                depth += usize::from(!is_empty);
                let (Event::Start(tag) | Event::Empty(tag)) = &event else {
                    unreachable!()
                };
                let name = local_name(tag.name().as_ref());
                match name.as_str() {
                    "Message" | "Item" if current.is_none() && !is_empty => {
                        current = Some(EwsItem::default());
                        item_depth = depth;
                        // 每条目起始重置游标，避免上一条目的 in_from/text_target 残留串台。
                        in_from = false;
                        text_target = None;
                    }
                    "Preview" if !is_empty && depth == item_depth + 1 => {
                        if let Some(item) = current.as_mut() {
                            let preview = reader
                                .read_text(tag.name())
                                .map_err(|error| parse_error(error.to_string()))?;
                            let preview = preview
                                .xml10_content()
                                .map_err(|error| parse_error(error.to_string()))?;
                            item.preview = super::preview::decode_preview(&preview)?;
                            depth -= 1;
                        }
                    }
                    "ItemId" if depth == item_depth + usize::from(!is_empty) => {
                        if let Some(item) = current.as_mut() {
                            read_list_item_id(tag, item);
                        }
                    }
                    "InternetMessageId" if !is_empty && depth == item_depth + 1 => {
                        if let Some(item) = current.as_mut() {
                            item.internet_message_id = read_internet_message_id(&mut reader, tag)?;
                            depth -= 1;
                        }
                    }
                    "Subject" => text_target = Some("subject"),
                    "IsRead" => text_target = Some("is_read"),
                    "HasAttachments" => text_target = Some("has_attachments"),
                    "DateTimeReceived" => text_target = Some("received"),
                    "DateTimeSent" => text_target = Some("sent"),
                    // 仅非自闭合 From 才进入发件人区间。
                    "From" if !is_empty => in_from = true,
                    "EmailAddress" if in_from => text_target = Some("from"),
                    _ => {}
                }
            }
            Event::Text(text) => {
                if let (Some(target), Some(item)) = (text_target, current.as_mut()) {
                    let value = xml_unescape(&String::from_utf8_lossy(text.as_ref()));
                    match target {
                        "subject" => item.subject = value,
                        "from" => item.from = value,
                        "is_read" => item.is_read = value.trim().eq_ignore_ascii_case("true"),
                        "has_attachments" => {
                            item.has_attachments = value.trim().eq_ignore_ascii_case("true");
                        }
                        "received" if chrono::DateTime::parse_from_rfc3339(&value).is_ok() => {
                            item.date_received = value;
                        }
                        "sent" if item.date_received.is_empty() => item.date_received = value,
                        _ => {}
                    }
                }
                text_target = None;
            }
            Event::End(tag) => {
                let name = local_name(tag.name().as_ref());
                match name.as_str() {
                    "From" => in_from = false,
                    "Message" | "Item" if depth == item_depth => {
                        if let Some(item) = current.take()
                            && !item.item_id.is_empty()
                        {
                            items.push(item);
                        }
                    }
                    _ => {}
                }
                depth = depth.saturating_sub(1);
                text_target = None;
            }
            _ => {}
        }
    }
    Ok(items)
}

fn read_list_item_id(tag: &quick_xml::events::BytesStart<'_>, item: &mut EwsItem) {
    for attr in tag.attributes().flatten() {
        let key = local_name(attr.key.as_ref());
        let value = xml_unescape(&String::from_utf8_lossy(&attr.value));
        match key.as_str() {
            "Id" => item.item_id = value,
            "ChangeKey" => item.change_key = value,
            _ => {}
        }
    }
}

fn read_internet_message_id(
    reader: &mut quick_xml::Reader<&[u8]>,
    tag: &quick_xml::events::BytesStart<'_>,
) -> AppResult<Option<String>> {
    let value = reader
        .read_text(tag.name())
        .map_err(|error| parse_error(error.to_string()))?;
    let value = value
        .xml10_content()
        .map_err(|error| parse_error(error.to_string()))?;
    let id = xml_unescape(&value);
    Ok((!id.trim().is_empty()).then(|| id.trim().to_owned()))
}
