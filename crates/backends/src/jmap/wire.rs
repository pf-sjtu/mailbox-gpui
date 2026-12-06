use super::*;

/// 构造 JMAP 请求。
#[must_use]
pub fn jmap_request(method_calls: Vec<JmapMethodCall>) -> JmapRequest {
    JmapRequest {
        using: vec![
            JMAP_MAIL_CAPABILITY.to_owned(),
            "urn:ietf:params:jmap:core".to_owned(),
        ],
        method_calls,
    }
}

/// 构造 JMAP 方法调用。
#[must_use]
pub fn method_call(name: &str, arguments: Value, call_id: &str) -> JmapMethodCall {
    JmapMethodCall {
        name: name.to_owned(),
        arguments,
        call_id: call_id.to_owned(),
    }
}

/// 解析 `Mailbox/get` 响应。
///
/// # Errors
///
/// 当响应缺少 list 或字段类型无效时返回协议错误。
pub fn parse_mailbox_get_response(value: &Value) -> AppResult<Vec<JmapMailbox>> {
    let (_, arguments) = first_method_response(value, "Mailbox/get", "mailboxes")?;
    let list = arguments
        .get("list")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("JMAP_MAILBOX_GET_INVALID", "missing mailbox list"))?;
    list.iter().map(parse_mailbox).collect()
}

/// 解析 `Email/query` 响应。
///
/// # Errors
///
/// 当响应缺少 ids 时返回协议错误。
pub fn parse_email_query_response(value: &Value) -> AppResult<Vec<String>> {
    let (_, arguments) = first_method_response(value, "Email/query", "email-query")?;
    string_array(arguments, "ids", "JMAP_EMAIL_QUERY_INVALID")
}

/// 解析 `Email/get` 响应。
///
/// # Errors
///
/// 当响应缺少 list 或字段类型无效时返回协议错误。
pub fn parse_email_get_response(value: &Value) -> AppResult<Vec<JmapEmail>> {
    let (_, arguments) = first_method_response(value, "Email/get", "email-get")?;
    let list = arguments
        .get("list")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("JMAP_EMAIL_GET_INVALID", "missing email list"))?;
    list.iter().map(parse_email).collect()
}

/// 解析 changes 响应。
///
/// # Errors
///
/// 当响应为 `cannotCalculateChanges` 以外的错误或字段缺失时返回协议错误。
pub fn parse_changes_response(value: &Value, call_id: &str) -> AppResult<JmapChanges> {
    let (method, arguments) = first_response_by_call_id(value, call_id)?;
    if method == "error" {
        let error_type = arguments
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if error_type == "cannotCalculateChanges" {
            return Ok(JmapChanges {
                new_state: String::new(),
                has_more_changes: false,
                created: Vec::new(),
                updated: Vec::new(),
                destroyed: Vec::new(),
                cannot_calculate_changes: true,
            });
        }
        return Err(protocol_error(
            "JMAP_METHOD_ERROR",
            format!("jmap method error: {error_type}"),
        ));
    }
    Ok(JmapChanges {
        has_more_changes: arguments
            .get("hasMoreChanges")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        new_state: arguments
            .get("newState")
            .and_then(Value::as_str)
            .ok_or_else(|| protocol_error("JMAP_CHANGES_INVALID", "missing newState"))?
            .to_owned(),
        created: string_array(arguments, "created", "JMAP_CHANGES_INVALID")?,
        updated: string_array(arguments, "updated", "JMAP_CHANGES_INVALID")?,
        destroyed: string_array(arguments, "destroyed", "JMAP_CHANGES_INVALID")?,
        cannot_calculate_changes: false,
    })
}

/// 解析方法响应顶层的 `state` 字符串（如 `Email/get` 的对象集合 state）。
///
/// # Errors
///
/// 当响应方法不符、返回错误或缺少 `state` 字段时返回协议错误。
pub fn parse_state_response(
    value: &Value,
    expected_method: &str,
    call_id: &str,
) -> AppResult<String> {
    let (_, arguments) = first_method_response(value, expected_method, call_id)?;
    arguments
        .get("state")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| protocol_error("JMAP_STATE_MISSING", "missing state in method response"))
}

/// 转义 JSON Pointer(RFC 6901) reference token：`~`→`~0`、`/`→`~1`（顺序不可颠倒）。
///
/// JMAP `Email/set` patch 键是 JSON Pointer，含 `/`/`~` 的自定义 keyword（如 `proj/x`）
/// 不转义会被服务端解析成嵌套路径而写错位置或被拒。
pub(crate) fn escape_json_pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// 构造 `Email/set` 更新邮件 keywords（标志）的请求。
///
/// 使用 JMAP patch 指针 `keywords/<kw>`：`add` 置 `true`，`remove` 置 `null`。
#[must_use]
pub fn build_email_set_keywords_request(
    jmap_account_id: &str,
    email_id: &str,
    add: &[&str],
    remove: &[&str],
) -> JmapRequest {
    let mut patch = serde_json::Map::new();
    for keyword in add {
        patch.insert(
            format!("keywords/{}", escape_json_pointer_token(keyword)),
            Value::Bool(true),
        );
    }
    for keyword in remove {
        patch.insert(
            format!("keywords/{}", escape_json_pointer_token(keyword)),
            Value::Null,
        );
    }
    jmap_request(vec![method_call(
        "Email/set",
        json!({
            "accountId": jmap_account_id,
            "update": { email_id: Value::Object(patch) }
        }),
        "email-set",
    )])
}

/// 构造 `Email/set` 移动邮件到目标 mailbox 的请求（整体替换 `mailboxIds`）。
#[must_use]
pub fn build_email_set_mailbox_request(
    jmap_account_id: &str,
    email_id: &str,
    mailbox_id: &str,
) -> JmapRequest {
    jmap_request(vec![method_call(
        "Email/set",
        json!({
            "accountId": jmap_account_id,
            "update": { email_id: { "mailboxIds": { mailbox_id: true } } }
        }),
        "email-set",
    )])
}

/// 构造 `EmailSubmission/set` 发送已存在草稿邮件的请求。
#[must_use]
pub fn build_email_submission_request(
    jmap_account_id: &str,
    identity_id: &str,
    email_id: &str,
) -> JmapRequest {
    let mut request = jmap_request(vec![method_call(
        "EmailSubmission/set",
        json!({
            "accountId": jmap_account_id,
            "create": {
                "submission": {
                    "identityId": identity_id,
                    "emailId": email_id
                }
            }
        }),
        "email-submission",
    )]);
    request
        .using
        .push("urn:ietf:params:jmap:submission".to_owned());
    request
}

/// 解析 `Email/set` / `EmailSubmission/set` 响应，校验目标 id 未进入 `notUpdated`/`notCreated`。
///
/// # Errors
///
/// 当响应为方法错误，或目标 id 出现在 `notUpdated`/`notCreated`/`notDestroyed` 中时返回协议错误。
pub fn parse_email_set_response(value: &Value, call_id: &str, target_id: &str) -> AppResult<()> {
    let (method, arguments) = first_response_by_call_id(value, call_id)?;
    if method == "error" {
        let error_type = arguments
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        return Err(protocol_error(
            "JMAP_SET_METHOD_ERROR",
            format!("jmap set error: {error_type}"),
        ));
    }
    for bucket in ["notUpdated", "notCreated", "notDestroyed"] {
        if let Some(failures) = arguments.get(bucket).and_then(Value::as_object)
            && let Some(detail) = failures.get(target_id)
        {
            let reason = detail
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            return Err(protocol_error(
                "JMAP_SET_REJECTED",
                format!("{bucket} {target_id}: {reason}"),
            ));
        }
    }
    Ok(())
}

pub(crate) fn first_method_response<'a>(
    value: &'a Value,
    expected_method: &str,
    expected_call_id: &str,
) -> AppResult<(&'a str, &'a Value)> {
    let (method, arguments) = first_response_by_call_id(value, expected_call_id)?;
    if method == "error" {
        return Err(protocol_error(
            "JMAP_METHOD_ERROR",
            format!(
                "jmap method {expected_call_id} returned error: {}",
                arguments
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            ),
        ));
    }
    if method != expected_method {
        return Err(protocol_error(
            "JMAP_METHOD_UNEXPECTED",
            format!("expected {expected_method}, got {method}"),
        ));
    }
    Ok((method, arguments))
}

pub(crate) fn first_response_by_call_id<'a>(
    value: &'a Value,
    expected_call_id: &str,
) -> AppResult<(&'a str, &'a Value)> {
    let calls = value
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol_error("JMAP_RESPONSE_INVALID", "missing methodResponses"))?;
    for call in calls {
        let items = call
            .as_array()
            .ok_or_else(|| protocol_error("JMAP_RESPONSE_INVALID", "method response is invalid"))?;
        let method = items
            .first()
            .and_then(Value::as_str)
            .ok_or_else(|| protocol_error("JMAP_RESPONSE_INVALID", "missing method name"))?;
        let arguments = items
            .get(1)
            .ok_or_else(|| protocol_error("JMAP_RESPONSE_INVALID", "missing arguments"))?;
        let call_id = items
            .get(2)
            .and_then(Value::as_str)
            .ok_or_else(|| protocol_error("JMAP_RESPONSE_INVALID", "missing call id"))?;
        if call_id == expected_call_id {
            return Ok((method, arguments));
        }
    }
    Err(protocol_error(
        "JMAP_CALL_ID_NOT_FOUND",
        format!("missing method response for {expected_call_id}"),
    ))
}
