//! 规则层校验器：GB 11643 身份证校验位、GB 32100 统一社会信用代码校验位、
//! Luhn 银行卡校验、IPv4/IPv6 合法性。校验失败的候选一律不得上报。

/// GB 11643-1999 加权因子（前 17 位）。
const ID_WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
/// GB 11643-1999 校验码表（mod 11 → 字符）。
const ID_CHECK: [char; 11] = ['1', '0', 'X', '9', '8', '7', '6', '5', '4', '3', '2'];

/// 18 位身份证校验位验证。`body17` 为前 17 位数字，`check` 为第 18 位。
///
/// 除校验位外还校验出生日期字段（第 7–14 位）的合理性，避免 18 位
/// Luhn 合法银行卡撞 ID 校验位被误报为身份证。
#[must_use]
pub fn id_card_valid(id: &str) -> bool {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() != 18 {
        return false;
    }
    if !chars[..17].iter().all(char::is_ascii_digit) {
        return false;
    }
    let sum: u32 = chars[..17]
        .iter()
        .zip(ID_WEIGHTS.iter())
        .map(|(c, w)| c.to_digit(10).unwrap_or(0) * w)
        .sum();
    let expected = ID_CHECK[(sum % 11) as usize];
    if chars[17].to_ascii_uppercase() != expected {
        return false;
    }
    // 出生日期 YYYYMMDD：年份 [1850, 2099]（覆盖百岁老人）、月 1-12、日 1-31。
    let num = |r: std::ops::Range<usize>| -> u32 {
        r.map(|i| chars[i].to_digit(10).unwrap_or(0))
            .fold(0u32, |a, d| a * 10 + d)
    };
    let (year, month, day) = (num(6..10), num(10..12), num(12..14));
    (1850..=2099).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// GB 32100-2015 字符集（去除 I O S Z V，共 31 个字符）。
const USCC_CHARSET: &[u8] = b"0123456789ABCDEFGHJKLMNPQRTUWXY";
/// GB 32100-2015 加权因子。
const USCC_WEIGHTS: [u32; 17] = [
    1, 3, 9, 27, 19, 26, 16, 17, 20, 29, 25, 13, 8, 24, 10, 30, 28,
];

/// 统一社会信用代码校验位验证（18 位，字符集见 `USCC_CHARSET`）。
#[must_use]
pub fn uscc_valid(code: &str) -> bool {
    let bytes = code.as_bytes();
    if bytes.len() != 18 {
        return false;
    }
    let mut sum: u32 = 0;
    for (i, &b) in bytes[..17].iter().enumerate() {
        match USCC_CHARSET.iter().position(|&c| c == b) {
            Some(value) => sum += u32::try_from(value).unwrap_or(0) * USCC_WEIGHTS[i],
            None => return false,
        }
    }
    let expected = USCC_CHARSET[((31 - (sum % 31)) % 31) as usize];
    bytes[17] == expected
}

/// Luhn 校验（银行卡号等纯数字串）。
#[must_use]
pub fn luhn_valid(digits: &str) -> bool {
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum: u32 = 0;
    for (i, b) in digits.bytes().rev().enumerate() {
        let mut d = u32::from(b - b'0');
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum.is_multiple_of(10)
}

/// IPv4 每段 0-255 的合法性校验。
#[must_use]
pub fn ipv4_valid(candidate: &str) -> bool {
    candidate.parse::<std::net::Ipv4Addr>().is_ok()
}

/// IPv6 合法性校验（含 `::` 压缩与 IPv4 嵌入形式）。
#[must_use]
pub fn ipv6_valid(candidate: &str) -> bool {
    candidate.parse::<std::net::Ipv6Addr>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_card_checksum() {
        assert!(id_card_valid("110101199003077539"));
        assert!(id_card_valid("440524188001010014"));
        assert!(id_card_valid("320106197711203331"));
        assert!(!id_card_valid("110101199003077538")); // 校验位错
        assert!(!id_card_valid("11010119900307753")); // 长度不足
        assert!(!id_card_valid("11010119900307753A")); // 非法字符
    }

    #[test]
    fn uscc_checksum() {
        // 真实世界校验通过样本（腾讯/阿里/百度）。
        assert!(uscc_valid("91440300708461136T"));
        assert!(uscc_valid("91330100799655058B"));
        assert!(uscc_valid("91110000802100433B"));
        assert!(!uscc_valid("91440300708461136X")); // 校验位错
        assert!(!uscc_valid("9144030070846113OT")); // 非法字符 O
    }

    #[test]
    fn luhn() {
        assert!(luhn_valid("6228480402526018153"));
        assert!(luhn_valid("6222021001091391"));
        assert!(!luhn_valid("6228480402526018154"));
        assert!(!luhn_valid("1234567890123456"));
        assert!(!luhn_valid("6228abcd"));
    }
}
