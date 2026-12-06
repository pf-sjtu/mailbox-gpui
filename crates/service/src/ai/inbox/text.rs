use super::*;

pub(crate) fn strip_html_to_plain(html: &str) -> String {
    let mut output = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut chars = html.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '<' => {
                in_tag = true;
                let rest: String = chars
                    .clone()
                    .take(4)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if rest.starts_with("br") || rest.starts_with("/p") || rest.starts_with("/div") {
                    output.push('\n');
                }
            }
            '>' => in_tag = false,
            _ if !in_tag => output.push(character),
            _ => {}
        }
    }
    let output = output
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    collapse_whitespace(&output)
}

pub(crate) fn collapse_whitespace(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut blank_run = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 {
                result.push('\n');
            }
            continue;
        }
        blank_run = 0;
        let mut last_space = false;
        for ch in trimmed.chars() {
            if ch.is_whitespace() {
                if !last_space {
                    result.push(' ');
                    last_space = true;
                }
            } else {
                last_space = false;
                result.push(ch);
            }
        }
        result.push('\n');
    }
    result.trim().to_owned()
}

pub(crate) fn truncate_chars(text: &str, max: usize) -> (String, bool) {
    let mut chars = text.chars();
    let out: String = chars.by_ref().take(max).collect();
    (out, chars.next().is_some())
}

pub(crate) fn looks_like_html_markup(value: &str) -> bool {
    let trimmed = value.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.starts_with('<')
        && (lower.contains("</")
            || lower.contains("<br")
            || lower.contains("<p")
            || lower.contains("<div")
            || lower.contains("<html"))
}

pub(crate) fn format_message_block(msg: &PreparedMessage) -> String {
    // 脱敏启用时整段块已过网关（Message scope），直接返回脱敏版。
    if let Some(redacted) = &msg.block_redacted {
        return redacted.clone();
    }
    let time = match msg.envelope.date_epoch {
        Some(epoch) => format_mail_local_timestamp(epoch, msg.utc_offset_secs),
        None => "unknown".to_owned(),
    };
    let nick = msg
        .envelope
        .from
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("-");
    format!(
        "[{}]\n标题：{}\n发信人：{}\n昵称：{}\n时间：{}\n正文：\n{}",
        msg.r#ref, msg.envelope.subject, msg.envelope.from.address, nick, time, msg.plain
    )
}

/// 本地时区 `YYMMDD-HH:mm:ss`（`utc_offset_secs` = 本地 − UTC）。
pub(crate) fn format_mail_local_timestamp(epoch_secs: i64, utc_offset_secs: i64) -> String {
    let local = epoch_secs.saturating_add(utc_offset_secs);
    let days = local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400);
    let hour = sod / 3600;
    let min = (sod % 3600) / 60;
    let sec = sod % 60;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:02}{:02}{:02}-{:02}:{:02}:{:02}",
        year.rem_euclid(100),
        month,
        day,
        hour,
        min,
        sec
    )
}

/// Howard Hinnant 的 `civil_from_days`（日序 → 公历）。
#[allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    reason = "日期算法在受限的公历范围内使用整数转换，保持既有公式"
)]
pub(crate) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}
