/// 解码 RFC 2047 encoded-word（`=?charset?encoding?text?=`）。
/// IMAP ENVELOPE / MIME 头的 subject 常带多个 encoded-word。
///
/// - **无** `=?...?=` 时：输入已是合法 UTF-8 字符串，原样返回（禁止按字节 `as char`，否则中文会乱码）。
/// - **有** encoded-word 时：解码 encoded-word，中间明文段按 UTF-8 字节切片拼回。
#[must_use]
pub fn decode_rfc2047(input: &str) -> String {
    if !input.contains("=?") {
        return input.to_owned();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut plain_start = 0;
    let flush_plain = |from: usize, to: usize, out: &mut String| {
        if from < to {
            out.push_str(&String::from_utf8_lossy(&bytes[from..to]));
        }
    };
    while i < bytes.len() {
        if bytes[i] == b'='
            && i + 2 < bytes.len()
            && bytes[i + 1] == b'?'
            && let Some(end) = find_encoded_word_end(&bytes[i..])
        {
            // end 为相对 `=?` 起点到结尾 `=` 的偏移（含 `?=` 的 `=`）。
            let segment = &input[i + 2..i + end - 1];
            if let Some(decoded) = decode_encoded_word(segment) {
                flush_plain(plain_start, i, &mut out);
                out.push_str(&decoded);
                i += end + 1;
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
                    i += 1;
                }
                plain_start = i;
                continue;
            }
        }
        i += 1;
    }
    flush_plain(plain_start, bytes.len(), &mut out);
    out
}

/// 修复「UTF-8 被按 Latin-1/byte-as-char 误解码」的 mojibake（如 `ä½ ç` → `你`）。
/// 仅当整串都能映射到 0..=255 且重解后更像正常文本时才替换。
#[must_use]
pub fn fix_utf8_mojibake(input: &str) -> String {
    if input.is_empty() || !looks_like_utf8_mojibake(input) {
        return input.to_owned();
    }
    let mut bytes = Vec::with_capacity(input.len());
    for ch in input.chars() {
        let Some(byte) = u8::try_from(ch as u32).ok() else {
            return input.to_owned();
        };
        bytes.push(byte);
    }
    match String::from_utf8(bytes) {
        Ok(fixed) if fixed != input && mojibake_score(&fixed) < mojibake_score(input) => fixed,
        _ => input.to_owned(),
    }
}

pub(crate) fn looks_like_utf8_mojibake(input: &str) -> bool {
    // 典型误解码：含 Latin-1 扩展字符（含 0x80-0xBF 的 ½ 等）且几乎无 CJK。
    let mut latin1ish = 0usize;
    let mut cjk = 0usize;
    for ch in input.chars() {
        let cp = ch as u32;
        if (0x80..=0xff).contains(&cp) {
            latin1ish += 1;
        }
        if (0x4e00..=0x9fff).contains(&cp) {
            cjk += 1;
        }
    }
    latin1ish >= 2 && cjk == 0
}

pub(crate) fn mojibake_score(s: &str) -> i32 {
    let mut score = 0i32;
    for ch in s.chars() {
        let cp = ch as u32;
        if (0x80..=0xff).contains(&cp) {
            score += 3;
        }
        if ch == '\u{FFFD}' {
            score += 5;
        }
        if (0x4e00..=0x9fff).contains(&cp) {
            score -= 2;
        }
    }
    score
}

/// 在 `=?...?=` 片段里找到结尾 `?=` 的相对位置（含开头的 `=?`，返回到结尾 `?=` 的总长度）。
pub(crate) fn find_encoded_word_end(slice: &[u8]) -> Option<usize> {
    // 结构 =?charset?enc?text?=  —— 至少 4 个 `?`
    let mut question_count = 0;
    for (idx, &byte) in slice.iter().enumerate().skip(2) {
        if byte == b'?' {
            question_count += 1;
            if question_count >= 3 && slice.get(idx + 1) == Some(&b'=') {
                return Some(idx + 1);
            }
        }
    }
    None
}

/// 解码一个 encoded-word 的中间段（去掉外层 `=?` 和 `?=` 后的部分）。
/// segment 形如 `UTF-8?B?5Lqk5aSn...` 或含 RFC 2231 语言后缀 `GB18030*zh-cn?B?...`。
pub(crate) fn decode_encoded_word(segment: &str) -> Option<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut parts = segment.splitn(3, '?');
    let raw_charset = parts.next()?;
    let charset = raw_charset
        .split('*')
        .next()
        .unwrap_or(raw_charset)
        .trim()
        .to_ascii_lowercase();
    let encoding = parts.next()?.to_ascii_lowercase();
    let text = parts.next()?;
    let decoded_bytes = match encoding.as_str() {
        "b" => STANDARD.decode(text).ok()?,
        "q" => decode_quoted_printable(text),
        _ => return None,
    };
    Some(decode_with_charset(&charset, &decoded_bytes))
}

/// Q 编码：`=` 转义 + `_` 表示空格。
pub(crate) fn decode_quoted_printable(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' => {
                out.push(b' ');
                i += 1;
            }
            b'=' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                    out.push(h * 16 + l);
                    i += 3;
                } else {
                    out.push(b'=');
                    i += 1;
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 按 charset 名无损解码字节；使用 `encoding_rs::Encoding::for_label` 覆盖
/// GB18030/GBK/Big5/ISO-2022-JP/Shift_JIS/EUC-KR/Windows-1252 等多语种编码，
/// 未知编码回退 UTF-8 lossy。
#[must_use]
pub fn decode_with_charset(charset: &str, bytes: &[u8]) -> String {
    let trimmed = charset.split('*').next().unwrap_or(charset).trim();
    let normalized = match trimmed.to_ascii_lowercase().as_str() {
        "cp936" | "ms936" => "gbk",
        "cp950" | "ms950" => "big5",
        "cp932" | "ms932" | "sjis" | "x-sjis" => "shift_jis",
        "cp949" | "ms949" => "euc-kr",
        "cp1252" => "windows-1252",
        _ => trimmed,
    };
    if let Some(encoding) = encoding_rs::Encoding::for_label(normalized.as_bytes()) {
        let (decoded, _) = encoding.decode_without_bom_handling(bytes);
        return decoded.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}
