use super::*;

/// 解析 `/open_api/settings` 响应中的域名与版本。
#[must_use]
pub fn parse_settings(value: &serde_json::Value) -> TempMailSettings {
    let domains = value
        .get("domains")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.get("value")
                        .and_then(serde_json::Value::as_str)
                        .or_else(|| item.as_str())
                        .map(str::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    TempMailSettings { domains, version }
}

/// 解析 `/api/mails` 响应为邮件列表。
#[must_use]
pub fn parse_mails(value: &serde_json::Value) -> Vec<TempMailMessage> {
    let Some(results) = mail_page_rows(value) else {
        return Vec::new();
    };
    results.iter().filter_map(parse_mail_item).collect()
}

pub(crate) fn parse_inbox_page(value: &serde_json::Value) -> AppResult<Vec<TempMailMessage>> {
    parse_receive_page(mail_page_rows(value), |item| {
        parse_mail_item(item).filter(|mail| mail.id > 0)
    })
}

fn mail_page_rows(value: &serde_json::Value) -> Option<&[serde_json::Value]> {
    value
        .get("results")
        .or_else(|| value.get("mails"))
        .or_else(|| value.get("data"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
}

fn parse_receive_page<T>(
    rows: Option<&[serde_json::Value]>,
    parse_item: impl Fn(&serde_json::Value) -> Option<T>,
) -> AppResult<Vec<T>> {
    // 分页同步用实际页长推进游标。任何一行无效都必须让整页失败。
    let invalid = || {
        AppError::validation(
            "TEMPMAIL_PAGE_INVALID",
            "临时邮箱接口缺少有效邮件列表或邮件 ID",
        )
    };
    rows.ok_or_else(invalid)?
        .iter()
        .map(|item| parse_item(item).ok_or_else(invalid))
        .collect()
}

/// 解析 `/api/mail/:id` 响应。
#[must_use]
pub fn parse_mail_detail(value: &serde_json::Value) -> Option<TempMailMessage> {
    if let Some(mail) = value.get("mail").or_else(|| value.get("result")) {
        return parse_mail_item(mail);
    }
    parse_mail_item(value)
}

/// 解析 `/api/sendbox` 或 `/admin/sendbox` 响应。
///
/// 上游行常见形态：`{ id, address, raw: "<JSON 字符串>", created_at }`，
/// 其中 `raw` 内嵌 `to_mail` / `subject` / `content` / `is_html`。
/// 也兼容扁平字段（单测与旧部署）。
#[must_use]
pub fn parse_sendbox(value: &serde_json::Value) -> Vec<TempMailSentMessage> {
    let Some(results) = sent_page_rows(value) else {
        return Vec::new();
    };
    results.iter().filter_map(parse_sendbox_item).collect()
}

pub(crate) fn parse_sent_page(value: &serde_json::Value) -> AppResult<Vec<TempMailSentMessage>> {
    parse_receive_page(sent_page_rows(value), |item| {
        parse_sendbox_item(item).filter(|mail| mail.id > 0)
    })
}

fn sent_page_rows(value: &serde_json::Value) -> Option<&[serde_json::Value]> {
    value
        .get("results")
        .or_else(|| value.get("items"))
        .or_else(|| value.get("mails"))
        .or_else(|| value.get("data"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
}

fn parse_sendbox_item(item: &serde_json::Value) -> Option<TempMailSentMessage> {
    let id = item.get("id").and_then(serde_json::Value::as_i64)?;
    let nested = parse_sendbox_raw_payload(item);
    let pick_str = |key: &str| -> String {
        string_field(item, key).if_empty_then(|| string_field(&nested, key))
    };
    let to_mail = pick_str("to_mail").if_empty_then(|| pick_str("to"));
    let subject = pick_str("subject");
    let to_name = item
        .get("to_name")
        .or_else(|| nested.get("to_name"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.is_empty());
    let created_at = pick_str("created_at");
    let status = item
        .get("status")
        .or_else(|| nested.get("status"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let content = nested
        .get("content")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            item.get("content")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .filter(|s| !s.is_empty())
        });
    let is_html = nested
        .get("is_html")
        .or_else(|| item.get("is_html"))
        .and_then(serde_json::Value::as_bool);
    Some(TempMailSentMessage {
        id,
        to_mail,
        to_name,
        subject,
        created_at,
        status,
        content,
        is_html,
    })
}

/// 从 sendbox 行的 `raw` 字段解出内嵌 JSON 对象；失败返回空对象。
pub(crate) fn parse_sendbox_raw_payload(item: &serde_json::Value) -> serde_json::Value {
    match item.get("raw") {
        Some(serde_json::Value::String(s)) => {
            serde_json::from_str(s).unwrap_or_else(|_| serde_json::json!({}))
        }
        Some(obj) if obj.is_object() => obj.clone(),
        _ => serde_json::json!({}),
    }
}

pub(crate) fn parse_mail_item(item: &serde_json::Value) -> Option<TempMailMessage> {
    let raw = string_field(item, "raw").if_empty_then(|| string_field(item, "content"));
    // 上游列表经常 subject/source 为空，主题在 raw MIME 头里（官方前端 processItem 解析 raw）。
    let headers = extract_headers_from_raw(&raw);
    let subject = string_field(item, "subject")
        .if_empty_then(|| headers.subject.clone())
        .if_empty_then(|| string_field(item, "message_subject"));
    let source = string_field(item, "source")
        .if_empty_then(|| headers.from.clone())
        .if_empty_then(|| string_field(item, "from"));
    let (server_codes, ai_extracts) = parse_ai_metadata(item);
    Some(TempMailMessage {
        id: i64_field(item, "id")?,
        source,
        address: string_field(item, "address"),
        subject,
        raw,
        created_at: string_field(item, "created_at"),
        server_codes,
        ai_extracts,
    })
}

#[derive(Default)]
pub(crate) struct RawHeaders {
    pub(crate) subject: String,
    pub(crate) from: String,
}

/// 从 raw MIME 头部提取 Subject/From（不拉完整 MIME 解析依赖）。
/// 仅扫头部到空行；支持简单折叠行；Subject 做基础 RFC2047 解码。
pub(crate) fn extract_headers_from_raw(raw: &str) -> RawHeaders {
    let mut headers = RawHeaders::default();
    if raw.is_empty() {
        return headers;
    }
    let head = raw
        .split("\r\n\r\n")
        .next()
        .unwrap_or_else(|| raw.split("\n\n").next().unwrap_or(raw));
    let mut current_name = String::new();
    let mut current_value = String::new();
    let flush = |name: &str, value: &str, headers: &mut RawHeaders| {
        let name = name.trim().to_ascii_lowercase();
        let value = unfold_and_trim(value);
        if name == "subject" && headers.subject.is_empty() {
            headers.subject = crate::imap::fix_utf8_mojibake(&crate::imap::decode_rfc2047(&value));
        } else if name == "from" && headers.from.is_empty() {
            headers.from = crate::imap::fix_utf8_mojibake(&crate::imap::decode_rfc2047(&value));
        }
    };
    for line in head.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            current_value.push(' ');
            current_value.push_str(line.trim());
            continue;
        }
        if !current_name.is_empty() {
            flush(&current_name, &current_value, &mut headers);
            current_name.clear();
            current_value.clear();
        }
        if let Some((name, value)) = line.split_once(':') {
            name.clone_into(&mut current_name);
            value.clone_into(&mut current_value);
        }
    }
    if !current_name.is_empty() {
        flush(&current_name, &current_value, &mut headers);
    }
    headers
}

pub(crate) fn unfold_and_trim(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

/// 解析 JSON 数字 id；兼容字符串数字（上游偶发 string 化）。
pub(crate) fn i64_field(value: &serde_json::Value, key: &str) -> Option<i64> {
    let field = value.get(key)?;
    if let Some(n) = field.as_i64() {
        return Some(n);
    }
    if let Some(n) = field.as_u64() {
        return i64::try_from(n).ok();
    }
    field.as_str()?.trim().parse().ok()
}

pub(crate) fn string_field(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default()
}

pub(crate) trait EmptyFallback {
    fn if_empty_then(self, fallback: impl FnOnce() -> String) -> String;
}

impl EmptyFallback for String {
    fn if_empty_then(self, fallback: impl FnOnce() -> String) -> String {
        if self.is_empty() { fallback() } else { self }
    }
}
