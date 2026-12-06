use super::*;

pub(crate) fn parse_from(raw: &str) -> EmailAddress {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return EmailAddress {
            display_name: None,
            address: "unknown@exchange.local".to_owned(),
        };
    }
    if let Some(start) = trimmed.rfind('<')
        && let Some(end) = trimmed.rfind('>')
        && end > start + 1
    {
        let address = trimmed[start + 1..end].trim().to_owned();
        let display = trimmed[..start].trim().trim_matches('"');
        return EmailAddress {
            display_name: (!display.is_empty()).then(|| display.to_owned()),
            address: if address.is_empty() {
                trimmed.to_owned()
            } else {
                address
            },
        };
    }
    EmailAddress {
        display_name: None,
        address: trimmed.to_owned(),
    }
}

/// 解析 EWS `DateTimeReceived`（如 `2026-07-09T15:56:44Z`）为 Unix epoch 秒。
///
/// 旧实现用「自公元 0 年累计天数」当 epoch，会把 2026 显示成 ~3996 年。
#[must_use]
pub(crate) fn parse_ews_datetime_epoch(value: &str) -> Option<i64> {
    let value = value.trim();
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|date| date.timestamp())
        .or_else(|| {
            ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
                .into_iter()
                .find_map(|format| chrono::NaiveDateTime::parse_from_str(value, format).ok())
                .map(|date| date.and_utc().timestamp())
        })
}

/// 明显错误的 epoch（旧 bug 产物 ~6.3e10，对应显示 ~3996 年）。
pub(crate) fn is_implausible_mail_epoch(epoch: i64) -> bool {
    // 1970-01-01 .. 2100-01-01
    !(0..=4_102_444_800).contains(&epoch)
}

#[allow(dead_code)]
pub(crate) fn _now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
