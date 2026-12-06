//! 跨账户中英文一次性验证码（OTP）确定性提取器。

use std::sync::OnceLock;

use regex::Regex;

struct OtpPatterns {
    cn_forward: Regex,
    en_forward: Regex,
    reverse: Regex,
    hyphenated: Regex,
}

fn patterns() -> &'static OtpPatterns {
    static PATTERNS: OnceLock<OtpPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| OtpPatterns {
        cn_forward: Regex::new(
            r"(?i)(?:验证码|校验码|动态码|授权码|确认码|安全码|激活码|登录码|取件码|一次性密码|一次性验证码)\s*(?:为|是|:|：|#|为：|如下)?\s*[【\[]?\s*([0-9]{4,8}|[A-Z0-9]{6,8})\s*[】\]]?",
        )
        .expect("cn otp regex must compile"),
        en_forward: Regex::new(
            r"(?i)(?:verification\s*code|security\s*code|one[- ]?time\s*(?:code|passcode|password|pin)|passcode|auth(?:entication)?\s*code|login\s*code|sign[- ]?in\s*code|2fa\s*code|mfa\s*code|confirm(?:ation)?\s*code|\botp\b)\s*(?:is|code\s*is|:|#|=|-|：)?\s*[【\[]?\s*([0-9]{4,8}|[A-Z0-9]{6,8})\s*[】\]]?",
        )
        .expect("en otp regex must compile"),
        reverse: Regex::new(
            r"(?i)\b([0-9]{4,8})\s*(?:is\s+your\s+(?:verification|security|one[- ]?time|login|2fa|mfa|confirmation)?\s*(?:code|passcode|pin|otp)|(?:为|是)(?:您的|本次|登录)?(?:验证码|校验码|动态码|安全码))",
        )
        .expect("reverse otp regex must compile"),
        hyphenated: Regex::new(
            r"(?i)(?:verification\s*code|security\s*code|passcode|\botp\b|验证码|动态码)\s*(?:is|:|：|为)?\s*([0-9]{3})-([0-9]{3})\b",
        )
        .expect("hyphenated otp regex must compile"),
    })
}

/// 从邮件主题与正文摘要中提取一次性验证码；无可靠命中则返回 `None`。
#[must_use]
pub fn extract_otp_code(subject: &str, text: &str) -> Option<String> {
    if let Some(code) = extract_from_slice(subject) {
        return Some(code);
    }
    extract_from_slice(text)
}

fn extract_from_slice(haystack: &str) -> Option<String> {
    if haystack.trim().is_empty() {
        return None;
    }
    let re = patterns();

    if let Some(caps) = re.hyphenated.captures(haystack)
        && let (Some(a), Some(b)) = (caps.get(1), caps.get(2))
    {
        return Some(format!("{}{}", a.as_str(), b.as_str()));
    }

    for regex in [&re.cn_forward, &re.en_forward, &re.reverse] {
        for caps in regex.captures_iter(haystack) {
            let Some(m) = caps.get(1) else {
                continue;
            };
            let candidate = m.as_str().trim();
            if is_plausible_otp(candidate, haystack, m.start(), m.end()) {
                return Some(candidate.to_owned());
            }
        }
    }
    None
}

fn is_plausible_otp(token: &str, haystack: &str, start: usize, end: usize) -> bool {
    if token.len() < 4 || token.len() > 8 {
        return false;
    }
    // 字母数字混合码至少包含 1 个数字，防止把普通英文单词（如 Verify/Expires）误识别为验证码。
    if !token.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    let after = &haystack[end..];
    let after_decimal =
        after.starts_with('.') && after.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
    if after.starts_with("年") || after_decimal || after.starts_with('%') || after.starts_with('元')
    {
        return false;
    }
    let before = &haystack[..start];
    if before.ends_with('$') || before.ends_with('¥') || before.ends_with('€') {
        return false;
    }
    // 避免纯 4 位年份在弱语境中误判（如 "2025" / "2026" 紧邻月份/版权符号）。
    if token.len() == 4
        && (token.starts_with("19") || token.starts_with("20"))
        && (after.starts_with('-') || after.starts_with('/') || before.ends_with("© "))
    {
        return false;
    }
    true
}
