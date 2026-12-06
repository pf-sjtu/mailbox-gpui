use super::*;

/// 构造 `/api/new_address` 请求体，省略空字段。
#[must_use]
pub fn new_address_body(name: Option<&str>, domain: Option<&str>) -> serde_json::Value {
    let mut body = serde_json::Map::new();
    if let Some(name) = name.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert(
            "name".to_owned(),
            serde_json::Value::String(name.to_owned()),
        );
    }
    if let Some(domain) = domain.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert(
            "domain".to_owned(),
            serde_json::Value::String(domain.to_owned()),
        );
    }
    serde_json::Value::Object(body)
}

/// 构造 `/api/send_mail` 请求体。
#[must_use]
pub fn send_mail_body(request: &TempMailSendRequest) -> serde_json::Value {
    serde_json::to_value(request).unwrap_or_else(|_| serde_json::json!({}))
}

pub(crate) fn temp_mail_status_ok(status: &str) -> bool {
    let status = status.trim().to_ascii_lowercase();
    !status.is_empty()
        && status != "failed"
        && status != "error"
        && status != "denied"
        && status != "no_balance"
        && !status.contains("fail")
        && !status.contains("error")
}

pub(crate) fn parse_send_result_strict(value: &serde_json::Value) -> AppResult<TempMailSendResult> {
    let explicit = ["success", "ok", "accepted"]
        .iter()
        .find_map(|key| value.get(key).and_then(serde_json::Value::as_bool));
    let status = value
        .get("status")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let confirmed_status = matches!(status.as_str(), "ok" | "success" | "sent" | "accepted");
    let rejected_status = matches!(
        status.as_str(),
        "failed" | "error" | "denied" | "no_balance"
    ) || status.contains("fail")
        || status.contains("error");
    let explicit_rejection = value
        .get("error")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|error| {
            let lower = error.to_ascii_lowercase();
            lower.contains("no balance") || lower.contains("no_balance") || lower.contains("denied")
        });
    if explicit.is_none() && !confirmed_status && !rejected_status && !explicit_rejection {
        return Err(AppError::validation(
            "TEMPMAIL_SEND_OUTCOME_UNKNOWN",
            "发送响应没有明确结果，需核验后再操作",
        ));
    }
    let mut normalized = value.clone();
    if let Some(flag) = explicit
        && let Some(object) = normalized.as_object_mut()
    {
        object.insert("success".to_owned(), serde_json::Value::Bool(flag));
    }
    let result = parse_send_result(&normalized);
    if result.is_success() {
        Ok(result)
    } else {
        Err(AppError::validation(
            "TEMPMAIL_SEND_REJECTED",
            result.message.unwrap_or_else(|| result.status.clone()),
        ))
    }
}

/// 解析 `/api/send_mail` 响应。
#[must_use]
pub fn parse_send_result(value: &serde_json::Value) -> TempMailSendResult {
    let explicit_ok = value
        .get("success")
        .or_else(|| value.get("ok"))
        .and_then(serde_json::Value::as_bool);
    let raw_status = value
        .get("status")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let ok = match explicit_ok {
        Some(value) => value,
        None => !raw_status.is_empty() && temp_mail_status_ok(&raw_status),
    };
    let status = if ok {
        if raw_status.is_empty() || temp_mail_status_ok(&raw_status) {
            if raw_status.is_empty() {
                "ok".to_owned()
            } else {
                raw_status
            }
        } else {
            "ok".to_owned()
        }
    } else if raw_status.is_empty() || temp_mail_status_ok(&raw_status) {
        "failed".to_owned()
    } else {
        raw_status
    };
    let message = value
        .get("message")
        .or_else(|| value.get("error"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    TempMailSendResult {
        status,
        saved: value.get("saved").and_then(serde_json::Value::as_bool),
        message,
    }
}
