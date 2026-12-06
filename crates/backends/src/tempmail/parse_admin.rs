use super::*;

/// 解析 `/admin/address_sender` 列表。
#[must_use]
pub fn parse_address_senders(value: &serde_json::Value) -> Vec<TempMailAddressSender> {
    let Some(results) = value
        .get("results")
        .or_else(|| value.get("items"))
        .or_else(|| value.get("data"))
        .and_then(serde_json::Value::as_array)
    else {
        return Vec::new();
    };
    results
        .iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(serde_json::Value::as_i64)?;
            let address = string_field(item, "address");
            if address.is_empty() {
                return None;
            }
            let balance = item
                .get("balance")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            let enabled = match item.get("enabled") {
                Some(serde_json::Value::Bool(b)) => *b,
                Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
                Some(serde_json::Value::String(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
                _ => false,
            };
            Some(TempMailAddressSender {
                id,
                address,
                balance,
                enabled,
            })
        })
        .collect()
}

/// 解析 `/admin/address` 响应。
#[must_use]
pub fn parse_admin_addresses(value: &serde_json::Value) -> Vec<TempMailAdminAddress> {
    let Some(results) = value
        .get("results")
        .or_else(|| value.get("addresses"))
        .or_else(|| value.get("data"))
        .and_then(serde_json::Value::as_array)
    else {
        return Vec::new();
    };
    results
        .iter()
        .filter_map(|item| {
            let address = string_field(item, "name")
                .if_empty_then(|| string_field(item, "address"))
                .if_empty_then(|| string_field(item, "email"));
            if !address.contains('@') {
                return None;
            }
            Some(TempMailAdminAddress {
                id: i64_field(item, "id")?,
                address,
                created_at: item
                    .get("created_at")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                updated_at: item
                    .get("updated_at")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                mail_count: item
                    .get("mail_count")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0),
                send_count: item
                    .get("send_count")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0),
                source_meta: item
                    .get("source_meta")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect()
}

/// 解析 `/admin/users` 响应中的地址列表。
#[must_use]
pub fn parse_admin_users(value: &serde_json::Value) -> Vec<TempMailAdminUser> {
    let Some(results) = value
        .get("results")
        .or_else(|| value.get("users"))
        .or_else(|| value.get("data"))
        .and_then(serde_json::Value::as_array)
    else {
        return Vec::new();
    };
    results
        .iter()
        .filter_map(|item| {
            let address = string_field(item, "address")
                .if_empty_then(|| string_field(item, "email"))
                .if_empty_then(|| string_field(item, "mail"));
            if !address.contains('@') {
                return None;
            }
            Some(TempMailAdminUser {
                id: item
                    .get("id")
                    .or_else(|| item.get("user_id"))
                    .and_then(serde_json::Value::as_i64),
                address,
                created_at: item
                    .get("created_at")
                    .or_else(|| item.get("createdAt"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect()
}

/// 解析 `metadata`：上游可能是对象，也可能是 JSON 字符串。
/// 兼容 `ai_extract` 单对象、`ai_extract_data.codes` 数组。
pub(crate) fn parse_ai_metadata(item: &serde_json::Value) -> (Vec<String>, Vec<TempMailAiExtract>) {
    let owned;
    let meta = match item.get("metadata") {
        Some(serde_json::Value::String(s)) => {
            owned = serde_json::from_str::<serde_json::Value>(s).ok();
            owned.as_ref()
        }
        Some(other) => Some(other),
        None => None,
    };
    let Some(meta) = meta else {
        return (Vec::new(), Vec::new());
    };

    let mut extracts = Vec::new();
    let mut codes = Vec::new();

    // 官方形态：metadata.ai_extract = { type, result, result_text }
    if let Some(ai) = meta.get("ai_extract")
        && let Some(extract) = parse_one_ai_extract(ai)
    {
        if extract.kind == "auth_code" || extract.kind == "code" {
            codes.push(extract.value.clone());
        }
        extracts.push(extract);
    }
    // 兼容数组
    if let Some(arr) = meta
        .get("ai_extracts")
        .or_else(|| meta.pointer("/ai_extract_data/items"))
        .and_then(serde_json::Value::as_array)
    {
        for item in arr {
            if let Some(extract) = parse_one_ai_extract(item) {
                if extract.kind == "auth_code" || extract.kind == "code" {
                    codes.push(extract.value.clone());
                }
                extracts.push(extract);
            }
        }
    }
    // 兼容旧 codes 数组
    if let Some(arr) = meta
        .pointer("/ai_extract_data/codes")
        .or_else(|| meta.get("codes"))
        .and_then(serde_json::Value::as_array)
    {
        for c in arr {
            if let Some(code) = c.as_str().map(str::to_owned).filter(|s| !s.is_empty()) {
                codes.push(code.clone());
                extracts.push(TempMailAiExtract {
                    kind: "auth_code".to_owned(),
                    value: code,
                    label: None,
                });
            }
        }
    }
    codes.dedup();
    (codes, extracts)
}

pub(crate) fn parse_one_ai_extract(value: &serde_json::Value) -> Option<TempMailAiExtract> {
    let kind = value
        .get("type")
        .or_else(|| value.get("kind"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("other")
        .to_owned();
    let result = value
        .get("result")
        .or_else(|| value.get("value"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let label = value
        .get("result_text")
        .or_else(|| value.get("label"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    Some(TempMailAiExtract {
        kind,
        value: result,
        label,
    })
}
