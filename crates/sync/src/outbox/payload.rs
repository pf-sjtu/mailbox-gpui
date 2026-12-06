use super::*;

pub(crate) fn payload_uuid(payload: &serde_json::Value, key: &str) -> AppResult<Uuid> {
    payload
        .get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            AppError::validation("OUTBOX_PAYLOAD_MISSING", format!("missing field {key}"))
        })
        .and_then(|raw| {
            Uuid::parse_str(raw).map_err(|error| {
                AppError::validation("OUTBOX_PAYLOAD_UUID_INVALID", error.to_string())
            })
        })
}

pub(crate) fn payload_optional_uuid(
    payload: &serde_json::Value,
    key: &str,
) -> AppResult<Option<Uuid>> {
    match payload.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(_) => payload_uuid(payload, key).map(Some),
    }
}

pub(crate) fn payload_optional_string(payload: &serde_json::Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn payload_optional_u32(payload: &serde_json::Value, key: &str) -> Option<u32> {
    match payload.get(key) {
        Some(serde_json::Value::Number(number)) => number
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0),
        Some(serde_json::Value::String(raw)) => raw.parse().ok().filter(|value: &u32| *value > 0),
        _ => None,
    }
}

pub(crate) fn payload_string(payload: &serde_json::Value, key: &str) -> AppResult<String> {
    payload
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            AppError::validation("OUTBOX_PAYLOAD_MISSING", format!("missing field {key}"))
        })
}

pub(crate) fn keyword_list(payload: &serde_json::Value, key: &str) -> Vec<String> {
    payload
        .get(key)
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn derive_flag(add: &[String], remove: &[String], keyword: &str) -> Option<bool> {
    if add.iter().any(|kw| kw == keyword) {
        Some(true)
    } else if remove.iter().any(|kw| kw == keyword) {
        Some(false)
    } else {
        None
    }
}
