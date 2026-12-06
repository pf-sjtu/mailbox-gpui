//! 实体类型、类别枚举与 Unicode 标量（char）偏移工具。
//!
//! 契约约定：所有 `start`/`end`/`split` 偏移均为 char 偏移、左闭右开，
//! 对非 Rust 调用方友好（见 design.md D2）。

use serde::{Deserialize, Serialize};

/// 敏感实体类别；JSON 序列化为大写下划线形式（如 `ID_CARD`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Kind {
    /// 人名。
    Person,
    /// 电话号码（手机/固话）。
    Phone,
    /// 电子邮箱。
    Email,
    /// 身份证号。
    IdCard,
    /// 银行卡号。
    BankCard,
    /// 护照号。
    Passport,
    /// 统一社会信用代码。
    Uscc,
    /// 地址。
    Address,
    /// 机构名。
    Org,
    /// 职位。
    Position,
    /// IP 地址（v4/v6）。
    Ip,
    /// 含 scheme 的 URL。
    Url,
    /// 即时通讯账号（微信/QQ 等）。
    ImAccount,
    /// 证券/资金账户。
    SecuritiesAccount,
    /// 其他未归类实体。
    Other,
}

/// 实体来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detector {
    /// 规则层命中。
    Rule,
    /// NER 模型命中。
    Ner,
}

/// 单个敏感实体命中（span）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    /// 起始 char 偏移（含）。
    pub start: u32,
    /// 结束 char 偏移（不含）。
    pub end: u32,
    /// 实体类别。
    pub kind: Kind,
    /// 命中片段原文。
    pub text: String,
    /// 置信度；规则层固定 1.0。
    pub score: f32,
    /// 检测来源。
    pub detector: Detector,
    /// 结构化切分点：EMAIL=`local_end`（`@` 的 char 偏移），
    /// URL=`host_end`（`scheme://host[:port]` 结束的 char 偏移），其他恒为 0。
    #[serde(default)]
    pub split: u32,
}

impl Entity {
    /// 构造一个规则层实体（score=1.0）。
    #[must_use]
    pub fn rule(start: u32, end: u32, kind: Kind, text: String, split: u32) -> Self {
        Self {
            start,
            end,
            kind,
            text,
            score: 1.0,
            detector: Detector::Rule,
            split,
        }
    }

    /// 构造一个 NER 实体。
    #[must_use]
    pub fn ner(start: u32, end: u32, kind: Kind, text: String, score: f32) -> Self {
        Self {
            start,
            end,
            kind,
            text,
            score,
            detector: Detector::Ner,
            split: 0,
        }
    }
}

/// 把 UTF-8 字节偏移换算为 char 偏移。
///
/// `byte_offset` 落在多字节字符中间时向上取整到该字符的结束位置之后
/// 的 char 边界——调用方应保证传入的是合法边界，此处做防御性处理。
#[must_use]
pub fn byte_to_char_offset(text: &str, byte_offset: usize) -> usize {
    // 统计起始字节位置小于 byte_offset 的字符数；落在多字节字符
    // 中间时自然向上取整到下一个 char 边界。
    text.char_indices()
        .take_while(|(b, _)| *b < byte_offset)
        .count()
}

/// 把 char 偏移换算为字节偏移；超出末尾时返回 `text.len()`。
#[must_use]
pub fn char_to_byte_offset(text: &str, char_offset: usize) -> usize {
    if char_offset == 0 {
        return 0;
    }
    match text.char_indices().nth(char_offset) {
        Some((byte_idx, _)) => byte_idx,
        None => text.len(),
    }
}

/// 按 char 偏移切出子串 `[start, end)`，越界自动收敛。
#[must_use]
pub fn char_slice(text: &str, start: usize, end: usize) -> &str {
    let total = text.chars().count();
    let start = start.min(total);
    let end = end.min(total).max(start);
    &text[char_to_byte_offset(text, start)..char_to_byte_offset(text, end)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_offsets_are_identity() {
        let text = "hello world";
        assert_eq!(byte_to_char_offset(text, 6), 6);
        assert_eq!(char_to_byte_offset(text, 6), 6);
        assert_eq!(char_slice(text, 0, 5), "hello");
    }

    #[test]
    fn chinese_offsets_convert_both_ways() {
        // 每个汉字 3 字节 UTF-8。
        let text = "请联系张三的电话";
        // byte(3) == char(1)，byte(9) == char(3)（"张三" 之后）
        assert_eq!(byte_to_char_offset(text, 3), 1);
        assert_eq!(byte_to_char_offset(text, 9), 3);
        assert_eq!(char_to_byte_offset(text, 3), 9);
        assert_eq!(char_slice(text, 3, 5), "张三");
        assert_eq!(char_to_byte_offset(text, 100), text.len());
        assert_eq!(byte_to_char_offset(text, text.len()), 8);
    }

    #[test]
    fn emoji_offsets_count_scalars() {
        // "😀" = 1 个 Unicode 标量（U+1F600），4 字节 UTF-8、2 个 UTF-16 码元。
        let text = "a😀b张";
        assert_eq!(text.chars().count(), 4);
        assert_eq!(byte_to_char_offset(text, 1), 1); // 'a' 之后
        assert_eq!(byte_to_char_offset(text, 5), 2); // '😀' 之后
        assert_eq!(char_to_byte_offset(text, 2), 5);
        assert_eq!(char_slice(text, 1, 2), "😀");
        assert_eq!(char_slice(text, 2, 4), "b张");
    }

    #[test]
    fn byte_offset_inside_multibyte_rounds_up() {
        let text = "中x";
        // byte 1 落在 "中" 内部 → 视作下一个 char 边界（"x" 处）。
        assert_eq!(byte_to_char_offset(text, 1), 1);
        assert_eq!(byte_to_char_offset(text, 2), 1);
        assert_eq!(byte_to_char_offset(text, 3), 1);
        assert_eq!(byte_to_char_offset(text, 4), 2);
    }

    #[test]
    fn char_slice_clamps_out_of_range() {
        let text = "abc中";
        assert_eq!(char_slice(text, 2, 99), "c中");
        assert_eq!(char_slice(text, 99, 100), "");
    }

    #[test]
    fn kind_serializes_uppercase() {
        assert_eq!(serde_json::to_string(&Kind::IdCard).unwrap(), "\"ID_CARD\"");
        assert_eq!(
            serde_json::to_string(&Kind::SecuritiesAccount).unwrap(),
            "\"SECURITIES_ACCOUNT\""
        );
        assert_eq!(serde_json::to_string(&Detector::Rule).unwrap(), "\"rule\"");
    }
}
