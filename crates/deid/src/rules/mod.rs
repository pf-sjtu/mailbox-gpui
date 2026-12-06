//! 规则层：零模型的正则 + 校验位检测。
//!
//! 所有命中 `score` 固定为 1.0、`detector = Rule`。带校验位的类别
//! （身份证/银行卡/USCC）校验失败一律不上报。
//!
//! `regex` crate 不支持 look-around，边界约束在 Rust 侧做：
//! 每条规则声明 `forbid_prev`/`forbid_next`（相邻字符属于该集合则拒绝），
//! 被拒候选从命中起点 +1 字符处继续扫描，避免漏掉错位的合法候选。
//! 规则之间的重叠按注册顺序裁决——排在前面的匹配器更具体，直接丢弃
//! 重叠的低优先级候选。

pub mod checks;

use std::sync::LazyLock;

use regex::Regex;

use crate::types::{Entity, Kind, byte_to_char_offset, char_slice};

/// 一次原始命中（字节偏移，`split` 为结构化切分点字节偏移）。
#[derive(Debug, Clone, Copy)]
struct RawHit {
    start: usize,
    end: usize,
    kind: Kind,
    split: usize,
}

/// 中国大陆手机（可带 `+86`/`86 ` 前缀）、固话（区号必须有 `-` 分隔），
/// 以及国际号码：`+` 国家码 + 7–12 位号码（分隔符任意，覆盖
/// `+1-415-667-8400` 与 `+14156678400` 形态）。
static RE_PHONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\+?86[\s-]?)?1[3-9]\d{9}|0\d{2,3}-\d{7,8}|\+\d{1,3}(?:[\s().\-]*\d){7,12}")
        .expect("phone regex")
});

/// `tel:` URI 中的号码：span 只覆盖号码本身（捕获组 1），保留 `tel:` 前缀。
/// 裸数字形态在 URI 上下文里必然是号码，规则层兜底 NER 对无分隔国际号码的漏检。
static RE_TEL_PHONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)tel:\s*([+\d][\d\s().\-]{5,17}\d)").expect("tel uri phone regex")
});

/// 邮箱；`split` 取 `@` 位置。
static RE_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9._%+-]+@(?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,}").expect("email regex")
});

/// 18 位身份证候选（校验位在 `checks::id_card_valid` 二次确认）。
static RE_ID_CARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{17}[\dXx]").expect("id card regex"));

/// 13–19 位银行卡候选（Luhn 在 `checks::luhn_valid` 二次确认）。
static RE_BANK_CARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{13,19}").expect("bank card regex"));

/// 护照启发式：E/G/D/P/S 开头 + 8 位数字（中国出入境证件常见前缀）。
static RE_PASSPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[EGDPS]\d{8}").expect("passport regex"));

/// 18 位统一社会信用代码候选（字符集已剔除 I O S Z V）。
static RE_USCC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[0-9A-HJ-NPQRTUWXY]{18}").expect("uscc regex"));

/// 含 scheme 的 URL；裸域名不命中。`split` 取 `scheme://host[:port]` 结束位置。
static RE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b[a-z][a-z0-9+.-]{0,15}://",
        r#"[^\s<>"'`），。；：、！？【】「」『』《》]+"#
    ))
    .expect("url regex")
});

/// 视作 URL 结尾噪音、需从命中尾部剔除的字符。
const URL_TRAILING_NOISE: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];

/// IPv4 候选（0-255 校验由 `checks::ipv4_valid` 完成）。
static RE_IPV4: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\d{1,3}\.){3}\d{1,3}").expect("ipv4 regex"));

/// IPv6 候选（最终由 `checks::ipv6_valid` 判定）。
static RE_IPV6: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[0-9A-Fa-f:]{2,}").expect("ipv6 regex"));

/// 微信/QQ 账号：必须紧跟上下文关键词，span 只覆盖账号本身（捕获组 1）。
static RE_IM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:微信|weixin|wechat|wx|q\s*q|qq)",
        r"\s*(?:号|id)?\s*[:：=＝~\-—]?\s*",
        r"([A-Za-z][A-Za-z0-9_-]{5,19}|[1-9]\d{4,10})"
    ))
    .expect("im regex")
});

/// 证券/资金账户：仅上下文关键词触发，span 只覆盖账号本身（捕获组 1）。
static RE_SECURITIES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?:证券账户|证券账号|资金账户|资金账号|股东账户|股东账号|一码通|客户编号|客户号)",
        r"\s*[:：=＝~\-—]?\s*([0-9A-Za-z]{4,20})"
    ))
    .expect("securities regex")
});

/// 结构化切分点种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Split {
    /// 无切分点。
    None,
    /// EMAIL：`@` 的字节偏移。
    EmailAt,
    /// URL：`scheme://host[:port]` 结束的字节偏移。
    UrlHostEnd,
}

/// 规则描述表项。
struct Rule {
    kind: Kind,
    re: &'static LazyLock<Regex>,
    /// span 捕获组（0 = 整体匹配）。
    group: usize,
    /// 前置字符属于该集合则拒绝。
    forbid_prev: fn(char) -> bool,
    /// span 结束后的下一字符属于该集合则拒绝。
    forbid_next: fn(char) -> bool,
    /// 候选校验器（校验位等）。
    validate: fn(&str) -> bool,
    /// 切分点计算方式。
    split: Split,
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}
fn is_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}
fn is_digit_or_dot(c: char) -> bool {
    c.is_ascii_digit() || c == '.'
}
fn is_im_tail(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}
fn is_digit_or_plus(c: char) -> bool {
    c.is_ascii_digit() || c == '+'
}
fn never(_: char) -> bool {
    false
}
fn always_valid(_: &str) -> bool {
    true
}
fn ipv6_candidate_valid(s: &str) -> bool {
    s.contains(':') && s.bytes().any(|b| b.is_ascii_hexdigit()) && checks::ipv6_valid(s)
}

/// 规则表：注册顺序即优先级（重叠时先注册者胜出）。
static RULES: &[Rule] = &[
    Rule {
        kind: Kind::IdCard,
        re: &RE_ID_CARD,
        group: 0,
        forbid_prev: is_alnum,
        forbid_next: is_alnum,
        validate: checks::id_card_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::BankCard,
        re: &RE_BANK_CARD,
        group: 0,
        forbid_prev: is_digit,
        forbid_next: is_digit,
        validate: checks::luhn_valid,
        split: Split::None,
    },
    // USCC 排在银行卡之后：18 位纯数字串可能同时满足两个校验，邮件中
    // 银行卡远比纯数字 USCC 常见；且无论判成哪类都会被脱敏，只影响标签。
    Rule {
        kind: Kind::Uscc,
        re: &RE_USCC,
        group: 0,
        forbid_prev: is_alnum,
        forbid_next: is_alnum,
        validate: checks::uscc_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::Url,
        re: &RE_URL,
        group: 0,
        forbid_prev: never,
        forbid_next: never,
        validate: always_valid,
        split: Split::UrlHostEnd,
    },
    Rule {
        kind: Kind::Email,
        re: &RE_EMAIL,
        group: 0,
        forbid_prev: never,
        forbid_next: never,
        validate: always_valid,
        split: Split::EmailAt,
    },
    Rule {
        kind: Kind::Phone,
        re: &RE_PHONE,
        group: 0,
        forbid_prev: is_digit_or_plus,
        forbid_next: is_digit,
        validate: always_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::Phone,
        re: &RE_TEL_PHONE,
        group: 1,
        forbid_prev: is_alnum,
        forbid_next: is_digit,
        validate: always_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::Passport,
        re: &RE_PASSPORT,
        group: 0,
        forbid_prev: is_alnum,
        forbid_next: is_alnum,
        validate: always_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::Ip,
        re: &RE_IPV4,
        group: 0,
        forbid_prev: is_digit_or_dot,
        forbid_next: is_digit_or_dot,
        validate: checks::ipv4_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::Ip,
        re: &RE_IPV6,
        group: 0,
        forbid_prev: is_alnum,
        forbid_next: is_alnum,
        validate: ipv6_candidate_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::ImAccount,
        re: &RE_IM,
        group: 1,
        forbid_prev: is_alnum,
        forbid_next: is_im_tail,
        validate: always_valid,
        split: Split::None,
    },
    Rule {
        kind: Kind::SecuritiesAccount,
        re: &RE_SECURITIES,
        group: 1,
        forbid_prev: is_alnum,
        forbid_next: is_alnum,
        validate: always_valid,
        split: Split::None,
    },
];

/// 规则层检测入口：返回按 `start` 升序、互不重叠的规则实体。
#[must_use]
pub fn detect_rules(text: &str) -> Vec<Entity> {
    let mut hits: Vec<RawHit> = Vec::new();
    for rule in RULES {
        hits.extend(scan_rule(text, rule));
    }

    hits.sort_by_key(|h| h.start);
    let mut accepted: Vec<RawHit> = Vec::new();
    for hit in hits {
        if accepted
            .iter()
            .any(|a| hit.start < a.end && a.start < hit.end)
        {
            continue; // 低优先级规则与高优先级重叠：丢弃
        }
        accepted.push(hit);
    }

    accepted
        .iter()
        .map(|h| {
            let start = u32::try_from(byte_to_char_offset(text, h.start)).unwrap_or(u32::MAX);
            let end = u32::try_from(byte_to_char_offset(text, h.end)).unwrap_or(u32::MAX);
            let split = if h.split == 0 {
                0
            } else {
                u32::try_from(byte_to_char_offset(text, h.split)).unwrap_or(u32::MAX)
            };
            Entity::rule(
                start,
                end,
                h.kind,
                char_slice(text, start as usize, end as usize).to_owned(),
                split,
            )
        })
        .collect()
}

/// 单条规则的扫描循环：边界/校验失败时从命中起点 +1 字符续扫。
fn scan_rule(text: &str, rule: &Rule) -> Vec<RawHit> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos <= text.len() {
        let Some(cap) = rule.re.captures_at(text, pos) else {
            break;
        };
        let Some(whole) = cap.get(0) else { break };
        let Some(span) = cap.get(rule.group) else {
            pos = advance_one_char(text, whole.start());
            continue;
        };
        let next_ok = text[span.end()..]
            .chars()
            .next()
            .is_none_or(|c| !(rule.forbid_next)(c));
        let prev_ok = text[..whole.start()]
            .chars()
            .next_back()
            .is_none_or(|c| !(rule.forbid_prev)(c));
        if prev_ok
            && next_ok
            && (rule.validate)(span.as_str())
            && let Some(hit) = make_hit(text, whole, span, rule)
        {
            out.push(hit);
            pos = span.end();
            continue;
        }
        pos = advance_one_char(text, whole.start());
    }
    out
}

/// 字节偏移向前进一个字符（防御多字节边界）。
fn advance_one_char(text: &str, byte: usize) -> usize {
    byte + text[byte..].chars().next().map_or(1, char::len_utf8)
}

/// 由捕获组构造 `RawHit`；URL 在此剔除尾部噪音并计算 `host_end`。
fn make_hit(
    _text: &str,
    _whole: regex::Match<'_>,
    span: regex::Match<'_>,
    rule: &Rule,
) -> Option<RawHit> {
    let (mut start, mut end) = (span.start(), span.end());
    let mut split = 0usize;
    match rule.split {
        Split::None => {}
        Split::EmailAt => {
            split = start + span.as_str().find('@')?;
        }
        Split::UrlHostEnd => {
            let trimmed = span.as_str().trim_end_matches(URL_TRAILING_NOISE).len();
            end = start + trimmed;
            let body = span.as_str().get(..trimmed)?;
            let scheme_end = body.find("://")? + 3;
            let authority = &body[scheme_end..];
            let authority_len = authority.find(['/', '?', '#']).unwrap_or(authority.len());
            if authority_len == 0 {
                return None;
            }
            // `host[:port]` 恒位于 authority 末尾（userinfo 在其前）。
            split = start + scheme_end + authority_len;
        }
    }
    let _ = &mut start;
    Some(RawHit {
        start,
        end,
        kind: rule.kind,
        split,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(usize, usize, Kind)> {
        detect_rules(text)
            .into_iter()
            .map(|e| (e.start as usize, e.end as usize, e.kind))
            .collect()
    }

    #[test]
    fn cn_mobile_and_landline() {
        let hits = kinds("联系 13800138000 或 010-12345678");
        assert!(hits.iter().any(|h| h.2 == Kind::Phone));
    }

    /// 命中 span 的原文片段（char 偏移切片）。
    fn slice(text: &str, start: usize, end: usize) -> String {
        text.chars().skip(start).take(end - start).collect()
    }

    #[test]
    fn intl_phone_with_plus_prefix() {
        // 国际号码：+ 国家码 + 7-12 位（分隔符任意）。
        for text in ["call +1-415-667-8400 now", "call +14156678400 now"] {
            let hits = kinds(text);
            assert!(
                hits.iter()
                    .any(|(s, e, k)| *k == Kind::Phone && slice(text, *s, *e).contains("415")),
                "{text} 应检出 Phone: {hits:?}"
            );
        }
    }

    #[test]
    fn tel_uri_masks_number_not_prefix() {
        let text = "call tel:+14156678400 end";
        let hits = kinds(text);
        let (s, e, _) = hits
            .iter()
            .find(|(_, _, k)| *k == Kind::Phone)
            .expect("tel: 号码应检出");
        let span = slice(text, *s, *e);
        assert!(!span.starts_with("tel:"), "tel: 前缀不应进 span: {span}");
        assert!(span.contains("14156678400"), "号码应完整覆盖: {span}");
    }

    #[test]
    fn hotel_colon_not_tel_uri() {
        // `hotel:` 词尾含 `tel:`，前缀边界必须拒绝误报（号码不带 `+`，
        // 避免同时命中国际号码规则干扰断言目标）。
        let hits = kinds("hotel:80012345678");
        assert!(
            hits.iter().all(|h| h.2 != Kind::Phone),
            "hotel: 不应检出 Phone: {hits:?}"
        );
    }

    #[test]
    fn long_digit_string_without_context_not_phone() {
        // 无上下文的长数字串（订单号等）不报 Phone。
        let hits = kinds("订单 2026092500112233 已发货");
        assert!(hits.iter().all(|h| h.2 != Kind::Phone));
    }
}
