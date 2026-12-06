//! `[[KIND_n]]` 占位符的归一化、渲染、替换与还原原语。
//!
//! 对应 design D4a：邮箱 `[[EMAIL_n]]@domain`、URL `scheme://host/[[URL_n]]`
//! 为部分保留形式；还原容忍模型对占位符的大小写/空白轻微改写。

use super::client::DeidEntity;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// 实体归一化键：邮箱全小写；电话去 `-`/空白/`+86` 前缀；URL 去尾部 `/`；其余原文。
///
/// `kind` 使用服务端返回的大写枚举名（`EMAIL` / `PHONE` / `URL` / ...）。
#[must_use]
pub fn normalize(kind: &str, text: &str) -> String {
    match kind {
        "EMAIL" => text.to_lowercase(),
        "PHONE" => {
            let digits: String = text
                .chars()
                .filter(|ch| !ch.is_whitespace() && *ch != '-')
                .collect();
            digits.strip_prefix("+86").unwrap_or(&digits).to_owned()
        }
        "URL" => text.trim_end_matches('/').to_owned(),
        _ => text.to_owned(),
    }
}

/// 渲染占位符。
///
/// - `EMAIL`：`[[EMAIL_n]]@{domain}`，`domain` 取原文 `split` 偏移（`local_end`，即 `@`
///   位置）之后的部分并小写；`split` 缺失/对不上时回退按 `@` 解析，仍无 `@` 则只输出占位符。
/// - `URL`：`{scheme}://{host[:port]}/[[URL_n]]`，前缀取原文前 `split`（`host_end`）个字符；
///   `split` 缺失或前缀不含 `://` 时只输出占位符。
/// - 其他 kind：`[[KIND_n]]`。
#[must_use]
pub fn render(kind: &str, ordinal: u32, original: &str, split: u32) -> String {
    match kind {
        "EMAIL" => {
            let placeholder = format!("[[EMAIL_{ordinal}]]");
            email_domain(original, split).map_or_else(
                || placeholder.clone(),
                |domain| format!("{placeholder}@{}", domain.to_lowercase()),
            )
        }
        "URL" => {
            if split > 0 {
                let prefix: String = original.chars().take(split as usize).collect();
                if prefix.contains("://") {
                    return format!("{prefix}/[[URL_{ordinal}]]");
                }
            }
            format!("[[URL_{ordinal}]]")
        }
        _ => format!("[[{kind}_{ordinal}]]"),
    }
}

/// 取 `@` 之后的域名部分（不含 `@`）；优先用服务端 `local_end` 切分点。
fn email_domain(original: &str, split: u32) -> Option<String> {
    let chars: Vec<char> = original.chars().collect();
    let at = split as usize;
    if at > 0 && at < chars.len() && chars[at] == '@' {
        let domain: String = chars[at + 1..].iter().collect();
        if !domain.is_empty() {
            return Some(domain);
        }
    }
    original
        .split_once('@')
        .map(|(_, domain)| domain.to_owned())
        .filter(|domain| !domain.is_empty())
}

/// 一个待替换的实体 span（`start`/`end` 为 Unicode 字符偏移，左闭右开）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeidSpan {
    /// 起始字符偏移（含）。
    pub start: usize,
    /// 结束字符偏移（不含）。
    pub end: usize,
    /// 大写类别枚举名。
    pub kind: String,
    /// 部分保留切分点（span 内相对偏移：`EMAIL`=`@` 下标、`URL`=`scheme://host[:port]` 前缀长，其他为 0）。
    pub split: u32,
}

impl From<&DeidEntity> for DeidSpan {
    fn from(entity: &DeidEntity) -> Self {
        Self {
            start: entity.start as usize,
            end: entity.end as usize,
            kind: entity.kind.clone(),
            split: entity.split,
        }
    }
}

/// [`apply_spans`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactOutcome {
    /// 替换后的脱敏文本。
    pub redacted: String,
    /// 本次实际使用的 `(kind, ordinal)` 占位符（首次出现序，去重），即还原 allowed 集合。
    pub used: Vec<(String, u32)>,
    /// 因重叠或越界被防御性丢弃的 span 数。
    pub dropped: usize,
}

/// 把 `text` 中的实体 span 替换为占位符。
///
/// `resolver(kind, normalized, original) -> ordinal` 由调用方（实体字典）分配编号；
/// 同一 `(kind, normalized)` 在一次调用内只 resolve 一次，多处出现复用同号。
/// span 之外的字符逐字保留；重叠 span 保留先出现的（`start` 升序、同 `start` 取输入序靠前者），
/// 其余丢弃并计入 [`RedactOutcome::dropped`]。
#[must_use]
pub fn apply_spans(
    text: &str,
    spans: &[DeidSpan],
    mut resolver: impl FnMut(&str, &str, &str) -> u32,
) -> RedactOutcome {
    // char 偏移 → byte 偏移映射（含末尾哨兵）。
    let mut char_to_byte: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
    char_to_byte.push(text.len());
    let char_count = char_to_byte.len() - 1;

    // 防御性过滤：丢弃空 span、越界 span 与重叠 span（保留 start 最小者）。
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&index| (spans[index].start, index));
    let mut kept: Vec<&DeidSpan> = Vec::with_capacity(spans.len());
    let mut dropped = 0usize;
    let mut last_end = 0usize;
    for index in order {
        let span = &spans[index];
        if span.start >= span.end || span.end > char_count || span.start < last_end {
            dropped += 1;
            continue;
        }
        last_end = span.end;
        kept.push(span);
    }

    let mut ordinals: HashMap<(String, String), u32> = HashMap::new();
    let mut used: Vec<(String, u32)> = Vec::new();
    let mut replacements: Vec<(usize, usize, String)> = Vec::with_capacity(kept.len());
    for span in kept {
        let byte_start = char_to_byte[span.start];
        let byte_end = char_to_byte[span.end];
        let original = &text[byte_start..byte_end];
        let normalized = normalize(&span.kind, original);
        let key = (span.kind.clone(), normalized);
        let ordinal = if let Some(&ordinal) = ordinals.get(&key) {
            ordinal
        } else {
            let ordinal = resolver(&span.kind, &key.1, original);
            ordinals.insert(key, ordinal);
            used.push((span.kind.clone(), ordinal));
            ordinal
        };
        // split 约定为 span 内相对偏移；超出 span 长度的值（如旧档案存的绝对偏移）
        // 防御性清零走兜底渲染，避免把未脱敏前缀泄漏到出站文本。
        let split = if span.split as usize > span.end - span.start {
            0
        } else {
            span.split
        };
        replacements.push((
            byte_start,
            byte_end,
            render(&span.kind, ordinal, original, split),
        ));
    }

    let mut redacted = text.to_owned();
    // 从后向前替换，span 外字符零改动。
    for (byte_start, byte_end, rendered) in replacements.into_iter().rev() {
        redacted.replace_range(byte_start..byte_end, &rendered);
    }
    RedactOutcome {
        redacted,
        used,
        dropped,
    }
}

/// design D4a 单一还原正则（大小写不敏感）：
/// 可选 `scheme://host/` 前缀 + `[[ KIND_n ]]` + 可选 `@domain` 后缀。
fn placeholder_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // design D4a 单一正则；`domain` 组放宽到 Unicode 字母数字以覆盖 IDN 域名。
        Regex::new(
            r"(?i)(?:(?P<scheme>[a-z][a-z0-9+.-]*://[^/\s]+)/)?(?P<ph>\[\[\s*(?P<kind>[A-Z_]+)_(?P<n>\d+)\s*\]\])(?P<domain>@[\p{L}\p{N}._-]+)?",
        )
        .expect("placeholder 还原正则是固定字面量")
    })
}

/// 把文本中的占位符还原为原文。
///
/// `allowed` 为本次任务实际使用过的 `(KIND, ordinal)` 集合（KIND 大写）；集合外的占位符
/// （含模型幻觉）原样保留。`lookup(kind, ordinal)` 返回完整原文（含原大小写/路径）。
/// `[[EMAIL_n]]@domain`、`scheme://host/[[URL_n]]` 作为整体单元还原；模型丢掉
/// domain/scheme 时仅凭 `[[KIND_n]]` 也能还原。非 EMAIL/URL 的 kind 若意外沾上
/// scheme 前缀或 `@domain` 后缀（原文里的字面量），还原时予以保留而非吞掉。
///
/// 实现上按 `ph` 组（`[[KIND_n]]` 本体）定位：EMAIL 的域名消耗以「`@` + 原文域名」
/// 的前缀匹配为准，而不是正则 domain 组的贪婪匹配——这样渲染域名里含正则字符类
/// 之外的字符（全角标点、空格）或占位符后紧跟字面量 `.`/`@x` 时都不会错位。
#[must_use]
#[allow(clippy::implicit_hasher)]
pub fn restore(
    text: &str,
    allowed: &HashSet<(String, u32)>,
    lookup: impl Fn(&str, u32) -> Option<String>,
) -> String {
    let re = placeholder_regex();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for caps in re.captures_iter(text) {
        let (Some(m), Some(ph)) = (caps.get(0), caps.name("ph")) else {
            continue;
        };
        let kind = caps["kind"].to_ascii_uppercase();
        let Ok(ordinal) = caps["n"].parse::<u32>() else {
            continue;
        };
        if !allowed.contains(&(kind.clone(), ordinal)) {
            continue; // 不消耗：跳过即可，后续 push_str 会原样带出。
        }
        let Some(original) = lookup(&kind, ordinal) else {
            continue;
        };
        out.push_str(&text[cursor..m.start()]);
        let prefix = &text[m.start()..ph.start()]; // 可选 `scheme://host/`
        let suffix = &text[ph.end()..m.end()]; // 可选 `@domain`
        let consumed_end = match kind.as_str() {
            "EMAIL" => {
                // 渲染形式 `[[EMAIL_n]]@domain`：scheme 前缀若意外存在是字面量，保留。
                out.push_str(prefix);
                match email_domain(&original, 0) {
                    // 原文无 @（渲染本不带域名）：匹配到的后缀全是字面量。
                    None => {
                        out.push_str(&original);
                        out.push_str(suffix);
                        m.end()
                    }
                    Some(orig_domain) => {
                        let expected = format!("@{}", orig_domain.to_lowercase());
                        out.push_str(&original);
                        let after = &text[ph.end()..];
                        if after
                            .get(..expected.len())
                            .is_some_and(|head| head.eq_ignore_ascii_case(&expected))
                        {
                            // 只消耗渲染域名本身；超出部分（如紧跟的句点）是字面量。
                            ph.end() + expected.len()
                        } else {
                            // 域名缺失或被模型改写：正则已吞的 domain 视作占位符单元。
                            m.end()
                        }
                    }
                }
            }
            // 渲染形式 `scheme://host/[[URL_n]]`：scheme 前缀属占位符单元；
            // @domain 后缀若存在是字面量，保留。
            "URL" if original.contains("://") => {
                out.push_str(&original);
                out.push_str(suffix);
                m.end()
            }
            // 其他 kind（含无 :// 的 URL 裸占位符）：前后缀都是字面量。
            _ => {
                out.push_str(prefix);
                out.push_str(&original);
                out.push_str(suffix);
                m.end()
            }
        };
        cursor = consumed_end;
    }
    out.push_str(&text[cursor..]);
    out
}
