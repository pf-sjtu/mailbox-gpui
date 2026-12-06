/// 从邮件主题/正文中识别验证码（OTP）。
///
/// 启发式：优先匹配验证码关键词附近的 4-8 位数字或字母数字串；找不到关键词时
/// 回退到全文中独立的 4-8 位纯数字串。返回去重后的候选，按出现顺序。
#[must_use]
pub fn extract_verification_codes(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    // CJK 关键词无词边界概念，子串匹配即可。
    let cjk_hit = ["验证码", "动态密码", "校验码"]
        .iter()
        .any(|kw| lower.contains(kw));
    // ASCII 关键词必须整词匹配，避免 "code" 命中 barcode/decode/qrcode 等误报。
    let ascii_hit = ["verification", "code", "otp", "one-time", "passcode"]
        .iter()
        .any(|kw| contains_ascii_word(&lower, kw));
    let has_keyword = cjk_hit || ascii_hit;

    let mut codes = Vec::new();
    let mut current = String::new();
    let push_token = |token: &str, codes: &mut Vec<String>| {
        let len = token.chars().count();
        if !(4..=8).contains(&len)
            || !token.chars().any(|c| c.is_ascii_digit())
            || !token.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return;
        }
        // 排除 CSS/资源指纹：纯 hex、带常见单位后缀形态、全小写长串无分隔等弱 OTP。
        let lower_tok = token.to_ascii_lowercase();
        if is_unlikely_otp_token(&lower_tok) {
            return;
        }
        let has_digits_only = token.chars().all(|c| c.is_ascii_digit());
        if (has_keyword || has_digits_only) && !codes.iter().any(|c| c == token) {
            codes.push(token.to_owned());
        }
    };
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch);
        } else {
            push_token(&current, &mut codes);
            current.clear();
        }
    }
    push_token(&current, &mut codes);
    codes
}

pub(crate) fn is_unlikely_otp_token(lower: &str) -> bool {
    // 仅拦明确的 CSS/资源关键字；OTP 本身可以是 hex 形态（如 A1B2C3）。
    // 主防护是详情路径不再对完整 MIME/CSS 扫码。
    const BLOCK: &[&str] = &[
        "woff2", "woff", "rgba", "edge", "device", "sha256", "u001", "px", "em", "rem",
    ];
    BLOCK.contains(&lower)
}

/// 整词匹配 ASCII 关键词：要求 `word` 两侧是非字母数字边界（或字符串端点）。
pub(crate) fn contains_ascii_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let wlen = word.len();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(word) {
        let idx = start + pos;
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let after = idx + wlen;
        let after_ok = after >= bytes.len() || !bytes[after].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}
