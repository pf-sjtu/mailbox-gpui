use std::collections::{HashMap, HashSet};

use mailbox_core::EmailAddress;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use super::item_req::item_id_xml;
use super::item_resp::parse_ews_reply_mailboxes;
use super::*;

impl EwsClient {
    /// 批量只读查询 To/Cc。每个请求 ID 都必须得到明确的结果。
    ///
    /// # Errors
    ///
    /// 输入 ID 重复或为空、鉴权或网络失败、服务端结果不完整或无法配对时返回错误。
    pub async fn get_item_recipients(
        &self,
        auth: &EwsAuth,
        item_ids: &[String],
    ) -> AppResult<HashMap<String, Vec<EmailAddress>>> {
        if item_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique = HashSet::with_capacity(item_ids.len());
        if item_ids
            .iter()
            .any(|id| id.is_empty() || !unique.insert(id))
        {
            return Err(AppError::validation(
                "EWS_RECIPIENT_IDS_INVALID",
                "EWS GetItem recipient IDs must be nonempty and unique",
            ));
        }
        let body = request(&self.config.server_version, item_ids);
        let response = self
            .post_soap(auth, &body)
            .await
            .map_err(|error| match error {
                AppError::Auth {
                    code, retryable, ..
                } => AppError::Auth {
                    code,
                    message: "EWS recipient request authentication failed".to_owned(),
                    retryable,
                },
                AppError::Network {
                    code, retryable, ..
                } => AppError::Network {
                    code,
                    message: "EWS recipient request failed".to_owned(),
                    retryable,
                },
                _ => get_failed(),
            })?;
        parse_response(&response, item_ids)
    }
}

fn request(server_version: &str, item_ids: &[String]) -> String {
    let ids: String = item_ids.iter().map(|id| item_id_xml(id, "")).collect();
    soap_envelope(
        server_version,
        &format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape>\
<t:AdditionalProperties><t:FieldURI FieldURI=\"message:ToRecipients\"/>\
<t:FieldURI FieldURI=\"message:CcRecipients\"/></t:AdditionalProperties>\
</m:ItemShape><m:ItemIds>{ids}</m:ItemIds></m:GetItem>"
        ),
    )
}

fn invalid_response() -> AppError {
    AppError::Internal {
        code: "EWS_RECIPIENT_RESPONSE_INVALID".to_owned(),
        message: "Unexpected EWS GetItem recipient response shape or item ID".to_owned(),
        retryable: true,
    }
}

fn get_failed() -> AppError {
    network_error(
        "EWS_RECIPIENT_GET_FAILED",
        "EWS GetItem recipient lookup failed",
    )
}

const RESPONSE_PATH: [&str; 4] = ["Envelope", "Body", "GetItemResponse", "ResponseMessages"];

fn parse_response(xml: &str, item_ids: &[String]) -> AppResult<HashMap<String, Vec<EmailAddress>>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().trim_text(true);
    let mut path = Vec::<String>::new();
    let mut seen_envelope = false;
    let mut seen_messages = false;
    let mut results = HashMap::with_capacity(item_ids.len());
    loop {
        match reader.read_event().map_err(|_| invalid_response())? {
            Event::Start(tag) => {
                let name = local_name(tag.name().as_ref());
                let depth = path.len();
                let in_response = path.iter().map(String::as_str).eq(RESPONSE_PATH);
                if in_response {
                    if name != "GetItemResponseMessage" {
                        return Err(invalid_response());
                    }
                    let expected_id = item_ids.get(results.len()).ok_or_else(invalid_response)?;
                    let class = attribute(&tag, b"ResponseClass")?.ok_or_else(invalid_response)?;
                    let fragment = reader
                        .read_text(tag.name())
                        .map_err(|_| invalid_response())?;
                    let fragment = fragment.xml10_content().map_err(|_| invalid_response())?;
                    let recipients = parse_result(&fragment, &class, expected_id)?;
                    if results.insert(expected_id.clone(), recipients).is_some() {
                        return Err(invalid_response());
                    }
                    continue;
                }
                if depth == 0 {
                    if seen_envelope || name != RESPONSE_PATH[0] {
                        return Err(invalid_response());
                    }
                    seen_envelope = true;
                }
                if name == "ResponseMessages"
                    && path
                        .iter()
                        .map(String::as_str)
                        .eq(RESPONSE_PATH[..3].iter().copied())
                {
                    if seen_messages {
                        return Err(invalid_response());
                    }
                    seen_messages = true;
                }
                path.push(name);
            }
            Event::End(_) => {
                path.pop().ok_or_else(invalid_response)?;
            }
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_)
                if path.is_empty() || path.iter().map(String::as_str).eq(RESPONSE_PATH) =>
            {
                return Err(invalid_response());
            }
            Event::Eof if path.is_empty() && seen_messages && results.len() == item_ids.len() => {
                return Ok(results);
            }
            Event::DocType(_) | Event::Eof => return Err(invalid_response()),
            _ => {}
        }
    }
}

fn attribute(tag: &BytesStart<'_>, key: &[u8]) -> AppResult<Option<String>> {
    let mut value = None;
    for attr in tag.attributes() {
        let attr = attr.map_err(|_| invalid_response())?;
        if attr.key.as_ref() == key {
            value = Some(
                attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map_err(|_| invalid_response())?
                    .into_owned(),
            );
        }
    }
    Ok(value)
}

#[derive(Default)]
struct ItemResult {
    code: Option<String>,
    has_items: bool,
    has_item: bool,
    id: Option<String>,
    to: Option<Vec<EmailAddress>>,
    cc: Option<Vec<EmailAddress>>,
}

fn parse_result(xml: &str, class: &str, expected_id: &str) -> AppResult<Vec<EmailAddress>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().trim_text(true);
    let mut result = ItemResult::default();
    let mut path = Vec::new();
    loop {
        match reader.read_event().map_err(|_| invalid_response())? {
            Event::Start(tag) => {
                let name = local_name(tag.name().as_ref());
                match (path.as_slice(), name.as_str()) {
                    ([], "ResponseCode") if result.code.is_none() => {
                        let code = reader
                            .read_text(tag.name())
                            .map_err(|_| invalid_response())?;
                        let code = code.xml10_content().map_err(|_| invalid_response())?;
                        result.code = Some(code.trim().to_owned());
                        continue;
                    }
                    ([], "Items") if !result.has_items => result.has_items = true,
                    (["Items"], _) if !result.has_item => result.has_item = true,
                    ([], "ResponseCode" | "Items") | (["Items"], _) => {
                        return Err(invalid_response());
                    }
                    (["Items", _], "ItemId") if result.id.is_none() => {
                        result.id = Some(attribute(&tag, b"Id")?.ok_or_else(invalid_response)?);
                    }
                    (["Items", _], "ToRecipients" | "CcRecipients") => {
                        let target = if name == "ToRecipients" {
                            &mut result.to
                        } else {
                            &mut result.cc
                        };
                        if target.is_some() {
                            return Err(invalid_response());
                        }
                        let span = reader
                            .read_text(tag.name())
                            .map_err(|_| invalid_response())?;
                        let span = span.xml10_content().map_err(|_| invalid_response())?;
                        *target =
                            Some(parse_ews_reply_mailboxes(&span).map_err(|_| invalid_response())?);
                        continue;
                    }
                    // 错误位置依赖顺序，含非预期 ItemId 时不能推定对应项。
                    (_, "ItemId") if class == "Error" || path.len() == 2 => {
                        return Err(invalid_response());
                    }
                    _ => {}
                }
                // 路径只有 Items 与其直接子项需要准确命名。
                path.push(if name == "Items" { "Items" } else { "" });
            }
            Event::End(_) => {
                path.pop().ok_or_else(invalid_response)?;
            }
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_)
                if path.is_empty() || path.as_slice() == ["Items"] =>
            {
                return Err(invalid_response());
            }
            Event::Eof if path.is_empty() => break,
            Event::Eof | Event::DocType(_) => return Err(invalid_response()),
            _ => {}
        }
    }
    match (class, result.code.as_deref()) {
        ("Success", Some("NoError")) if result.id.as_deref() == Some(expected_id) => {
            let mut recipients = result.to.unwrap_or_default();
            recipients.extend(result.cc.unwrap_or_default());
            Ok(recipients)
        }
        // EWS 每个请求 ID 按原顺序返回一个响应；这个错误允许省略 Items 或返回空 Items。
        ("Error", Some("ErrorItemNotFound")) if !result.has_item => Ok(Vec::new()),
        ("Success", Some("NoError")) | ("Error", Some("ErrorItemNotFound")) | (_, None) => {
            Err(invalid_response())
        }
        _ => Err(get_failed()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(messages: &str) -> String {
        format!(
            r#"<s:Envelope xmlns:s="{SOAP_NS}" xmlns:m="{MESSAGES_NS}" xmlns:t="{TYPES_NS}"><s:Body><m:GetItemResponse><m:ResponseMessages>{messages}</m:ResponseMessages></m:GetItemResponse></s:Body></s:Envelope>"#
        )
    }

    fn item(id: &str, fields: &str) -> String {
        format!(
            r#"<m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:Message><t:ItemId Id="{id}"/>{fields}</t:Message></m:Items></m:GetItemResponseMessage>"#
        )
    }

    fn failure(code: &str, fields: &str) -> String {
        format!(
            r#"<m:GetItemResponseMessage ResponseClass="Error"><m:MessageText>private message</m:MessageText><m:ResponseCode>{code}</m:ResponseCode>{fields}</m:GetItemResponseMessage>"#
        )
    }

    #[test]
    fn batch_get_item_requests_only_to_and_cc() {
        let xml = request("Exchange2010_SP2", &["a&b".to_owned(), "second".to_owned()]);
        assert!(xml.contains("<t:BaseShape>IdOnly</t:BaseShape>"));
        assert!(xml.contains(r#"<t:ItemId Id="a&amp;b"/><t:ItemId Id="second"/>"#));
        assert_eq!(xml.matches("<t:FieldURI ").count(), 2);
        for name in ["ToRecipients", "CcRecipients"] {
            assert!(xml.contains(&format!(r#"FieldURI="message:{name}""#)));
        }
        for name in ["BodyType", "MimeContent", "Attachments", "BccRecipients"] {
            assert!(!xml.contains(name));
        }
    }

    #[test]
    fn batch_get_item_preserves_explicit_empty_and_missing_results() {
        let xml = response(&format!(
            "{}{}{}",
            item(
                "a&amp;b",
                concat!(
                    "<t:ToRecipients><t:Mailbox><t:Name>A &amp; B</t:Name><t:EmailAddress>to@example.test</t:EmailAddress></t:Mailbox></t:ToRecipients>",
                    "<t:CcRecipients><t:Mailbox><t:EmailAddress>cc@example.test</t:EmailAddress></t:Mailbox></t:CcRecipients>",
                    "<t:BccRecipients><t:Mailbox><t:EmailAddress>bcc@example.test</t:EmailAddress></t:Mailbox></t:BccRecipients>",
                ),
            ),
            failure("ErrorItemNotFound", "<m:Items/>"),
            item("empty", "<t:ToRecipients/>"),
        ));
        let result =
            parse_response(&xml, &["a&b".into(), "missing".into(), "empty".into()]).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result["a&b"][0].display_name.as_deref(), Some("A & B"));
        assert_eq!(
            result["a&b"]
                .iter()
                .map(|entry| entry.address.as_str())
                .collect::<Vec<_>>(),
            ["to@example.test", "cc@example.test"]
        );
        assert!(result["missing"].is_empty());
        assert!(result["empty"].is_empty());
    }

    #[test]
    fn batch_get_item_rejects_unmatched_and_ambiguous_results() {
        let ids = ["first".into(), "second".into()];
        let first = item("first", "");
        let second = item("second", "");
        let ambiguous = failure(
            "ErrorItemNotFound",
            "<m:Items><t:Message><t:ItemId Id=\"first\"/></t:Message></m:Items>",
        );
        for messages in [
            first.clone(),
            format!("{second}{first}"),
            format!("{first}{first}"),
            format!("{first}{ambiguous}"),
            format!("{first}{second}{second}"),
            format!("{first}{}", second.replace("<t:ItemId Id=\"second\"/>", "")),
        ] {
            let error = parse_response(&response(&messages), &ids).unwrap_err();
            assert!(
                matches!(error, AppError::Internal { code, .. } if code == "EWS_RECIPIENT_RESPONSE_INVALID")
            );
        }
    }

    #[test]
    fn batch_get_item_keeps_temporary_errors_and_response_details_private() {
        let xml = response(&failure("ErrorServerBusy", ""));
        let error = parse_response(&xml, &["first".into()]).unwrap_err();
        assert!(!error.to_string().contains("private message"));
        assert!(
            matches!(error, AppError::Network { code, retryable: true, .. } if code == "EWS_RECIPIENT_GET_FAILED")
        );
    }
}
