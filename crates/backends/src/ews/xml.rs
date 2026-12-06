use super::*;

/// 转义 XML 文本内容。
pub(crate) fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 反转义常见 XML 实体（顺序保证 `&amp;` 最后还原，避免二次解码）。
pub(crate) fn xml_unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub(crate) fn soap_envelope(server_version: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<soap:Envelope xmlns:soap=\"{SOAP_NS}\" xmlns:t=\"{TYPES_NS}\" xmlns:m=\"{MESSAGES_NS}\">\
<soap:Header><t:RequestServerVersion Version=\"{server_version}\"/></soap:Header>\
<soap:Body>{body}</soap:Body></soap:Envelope>"
    )
}

pub(crate) fn extract_ews_error_text(xml: &str) -> Option<String> {
    for local in ["MessageText", "ResponseCode"] {
        let start_pat = format!("{local}>");
        if let Some(start) = xml.find(&start_pat) {
            let rest = &xml[start + start_pat.len()..];
            if let Some(end) = rest.find("</") {
                let text = xml_unescape(rest[..end].trim());
                if !text.is_empty() && !text.contains('<') {
                    return Some(text);
                }
            }
        }
    }
    None
}

pub(crate) fn require_ews_success(response: &str, code: &str) -> AppResult<()> {
    if response.contains("ResponseClass=\"Error\"") || response.contains("ResponseClass='Error'") {
        let detail = extract_ews_error_text(response)
            .unwrap_or_else(|| response.chars().take(400).collect());
        return Err(network_error(code, detail));
    }
    Ok(())
}

pub(crate) fn ews_response_item_missing(xml: &str) -> bool {
    xml.contains("ErrorItemNotFound") || xml.contains("ErrorInvalidId")
}

pub(crate) fn ews_error_is_item_missing(error: &AppError) -> bool {
    let raw = error.to_string();
    raw.contains("ErrorItemNotFound") || raw.contains("ErrorInvalidId")
}

pub(crate) fn network_error(code: &str, message: impl Into<String>) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.into(),
        retryable: true,
    }
}

pub(crate) fn local_name(raw: &[u8]) -> String {
    let name = String::from_utf8_lossy(raw);
    name.rsplit(':').next().unwrap_or(&name).to_owned()
}

pub(crate) fn parse_error(message: impl Into<String>) -> AppError {
    AppError::Internal {
        code: "EWS_XML_PARSE_FAILED".to_owned(),
        message: message.into(),
        retryable: false,
    }
}
