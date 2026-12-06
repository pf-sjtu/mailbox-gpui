use super::*;

/// 列表路径：只用服务端 AI 抽取码，不对完整 raw MIME 做本地扫码（性能）。
pub(crate) fn temp_mail_list_codes(server_codes: Vec<String>) -> Vec<String> {
    server_codes
}

/// 详情路径：服务端码优先，否则主题 + 纯文本启发式。
pub(crate) fn temp_mail_detail_codes(
    subject: &str,
    text: &str,
    server_codes: Vec<String>,
) -> Vec<String> {
    if !server_codes.is_empty() {
        return server_codes;
    }
    let mut codes = mailbox_backends::tempmail::extract_verification_codes(subject);
    codes.extend(mailbox_backends::tempmail::extract_verification_codes(text));
    codes.dedup();
    codes
}

pub(crate) fn map_ai_extracts(
    items: Vec<mailbox_backends::tempmail::TempMailAiExtract>,
) -> Vec<TempMailAiExtractDto> {
    items
        .into_iter()
        .map(|item| TempMailAiExtractDto {
            kind: item.kind,
            value: item.value,
            label: item.label,
        })
        .collect()
}

pub(crate) fn map_temp_mail_message(
    mail: mailbox_backends::tempmail::TempMailMessage,
) -> TempMailMessageDto {
    let extracts = map_ai_extracts(mail.ai_extracts);
    let mut codes = temp_mail_list_codes(mail.server_codes);
    if codes.is_empty() {
        for item in &extracts {
            if item.kind == "auth_code" || item.kind == "code" {
                codes.push(item.value.clone());
            }
        }
        codes.dedup();
    }
    TempMailMessageDto {
        id: mail.id,
        source: fix_utf8_mojibake(&mail.source),
        subject: fix_utf8_mojibake(&mail.subject),
        created_at: mail.created_at,
        codes,
        extracts,
    }
}

/// 从 MIME Date / 服务端 `created_at` 推断 epoch（北京时间展示由前端 timezone 负责）。
pub(crate) fn temp_mail_date_epoch(
    mail: &mailbox_backends::tempmail::TempMailMessage,
) -> Option<i64> {
    if let Some(message) = MessageParser::default().parse(mail.raw.as_bytes())
        && let Some(date) = message.date()
    {
        return Some(date.to_timestamp());
    }
    // 常见格式 2026-07-08 00:51:43 或带 T/Z
    let s = mail.created_at.trim();
    if s.is_empty() {
        return current_epoch_secs().ok();
    }
    let normalized = s.replace('T', " ").trim_end_matches('Z').to_owned();
    // 尽力解析 YYYY-MM-DD HH:MM:SS 为 UTC 秒；失败则用当前时间。
    if let Ok(parsed) = time_parse_utc_naive(&normalized) {
        return Some(parsed);
    }
    current_epoch_secs().ok()
}

pub(crate) fn time_parse_utc_naive(s: &str) -> Result<i64, ()> {
    // 仅支持 "YYYY-MM-DD HH:MM:SS" 或 "YYYY-MM-DD HH:MM"
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 2 {
        return Err(());
    }
    let ymd: Vec<i32> = parts[0].split('-').filter_map(|p| p.parse().ok()).collect();
    let hms: Vec<i32> = parts[1].split(':').filter_map(|p| p.parse().ok()).collect();
    if ymd.len() != 3 || hms.len() < 2 {
        return Err(());
    }
    let (y, mo, d) = (ymd[0], ymd[1], ymd[2]);
    let (h, mi, se) = (hms[0], hms[1], hms.get(2).copied().unwrap_or(0));
    // 粗算 Unix 秒（按 UTC）；足够排序/展示，精度足够列表用。
    if !(1970..=2100).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return Err(());
    }
    let days = days_from_civil(y, mo, d);
    Ok(i64::from(days) * 86_400 + i64::from(h) * 3600 + i64::from(mi) * 60 + i64::from(se))
}

/// Howard Hinnant `days_from_civil`（公历 → 相对 1970-01-01 的天数）。
#[allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "日期算法在受限的公历范围内使用整数转换，保持既有公式"
)]
pub(crate) fn days_from_civil(y: i32, m: i32, d: i32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) as u32 + 2) / 5 + d as u32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe as i32) - 719_468
}

pub(crate) fn parse_temp_mail_body(raw: &str) -> (String, Option<String>) {
    let bytes = raw.as_bytes();
    let trimmed = raw.trim_start();
    // 裸 HTML（无 MIME 头）
    if trimmed.starts_with('<') {
        let html = decode_quoted_printable_loose(raw);
        return (strip_simple_html(&html), Some(html));
    }
    let Some(message) = MessageParser::default().parse(bytes) else {
        let fallback = decode_quoted_printable_loose(raw);
        return (fallback.clone(), None);
    };
    let mut text = message
        .body_text(0)
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_default();
    let mut html = message.body_html(0).map(std::borrow::Cow::into_owned);
    // mail-parser 偶发未展开 QP 时正文仍含 `=3D` / soft-break，做兜底解码。
    if looks_like_quoted_printable(&text) {
        text = decode_quoted_printable_loose(&text);
    }
    if let Some(h) = html.as_ref()
        && looks_like_quoted_printable(h)
    {
        html = Some(decode_quoted_printable_loose(h));
    }
    if text.is_empty() && html.is_none() {
        let fallback = decode_quoted_printable_loose(raw);
        return (fallback, None);
    }
    (text, html)
}

pub(crate) fn looks_like_quoted_printable(s: &str) -> bool {
    s.contains("=3D") || s.contains("=\r\n") || s.contains("=\n")
}

/// 宽松 quoted-printable 解码（仅作兜底，避免 `charset=3D\"utf-8\"` 类乱码）。
pub(crate) fn decode_quoted_printable_loose(input: &str) -> String {
    if !looks_like_quoted_printable(input) {
        return input.to_owned();
    }
    let mut out = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 1 < bytes.len() && (bytes[i + 1] == b'\n') {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 2 < bytes.len() {
                let h1 = bytes[i + 1];
                let h2 = bytes[i + 2];
                if h1.is_ascii_hexdigit() && h2.is_ascii_hexdigit() {
                    let hex = [h1, h2];
                    if let Ok(s) = std::str::from_utf8(&hex)
                        && let Ok(v) = u8::from_str_radix(s, 16)
                    {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn strip_simple_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn temp_mail_message_id(account_id: Uuid, temp_address_id: Uuid, mail_id: i64) -> Uuid {
    Uuid::new_v5(
        &account_id,
        format!("temp-mail:{temp_address_id}:{mail_id}").as_bytes(),
    )
}

pub(crate) fn temp_mail_sent_message_id(
    account_id: Uuid,
    temp_address_id: Uuid,
    mail_id: i64,
) -> Uuid {
    Uuid::new_v5(
        &account_id,
        format!("temp-mail-sent:{temp_address_id}:{mail_id}").as_bytes(),
    )
}

pub(crate) fn parse_from_address(source: &str) -> EmailAddress {
    // 兼容 `Name <addr@x.com>` 与纯地址。
    if let Some(start) = source.rfind('<')
        && let Some(end) = source.rfind('>')
        && end > start + 1
    {
        let address = source[start + 1..end].trim().to_owned();
        let display = source[..start].trim().trim_matches('"');
        return EmailAddress {
            display_name: (!display.is_empty()).then(|| display.to_owned()),
            address: if address.is_empty() {
                source.trim().to_owned()
            } else {
                address
            },
        };
    }
    EmailAddress {
        display_name: None,
        address: source.trim().to_owned(),
    }
}

pub(crate) fn parse_temp_created_at_epoch(created_at: &str) -> Option<i64> {
    let s = created_at.trim();
    if s.is_empty() {
        return None;
    }
    let normalized = s.replace('T', " ").trim_end_matches('Z').to_owned();
    time_parse_utc_naive(&normalized).ok()
}
