//! 模型标签 → `Kind` 映射。
//!
//! `labels.json` 支持两种形态：`["O","B-PERSON",...]` 数组或
//! `{"0":"O","1":"B-PERSON"}` 对象。未知实体标签映射为 `None`（跳过），
//! 避免把 book/game/scene 之类无关类别误报为 PII。

use std::collections::HashMap;

use crate::types::Kind;

/// 把 BIO 标签的实体部分（去掉 `B-`/`I-` 前缀）映射为 `Kind`。
///
/// 覆盖候选模型的常见命名：OpenMed PII（PERSON/ADDRESS/ORG/…）与
/// cluener2020（name/address/company/organization/government/position）。
#[must_use]
pub fn label_to_kind(label: &str) -> Option<Kind> {
    let upper = label.to_ascii_uppercase();
    match upper.as_str() {
        "PERSON" | "PER" | "NAME" | "PATIENT" => Some(Kind::Person),
        "ADDRESS" | "ADDR" | "LOC" | "LOCATION" => Some(Kind::Address),
        "ORG" | "ORGANIZATION" | "COMPANY" | "GOVERNMENT" | "INSTITUTION" => Some(Kind::Org),
        "POSITION" | "TITLE" | "JOB" => Some(Kind::Position),
        "PHONE" | "TEL" | "MOBILE" => Some(Kind::Phone),
        "EMAIL" | "MAIL" => Some(Kind::Email),
        "ID_CARD" | "IDCARD" | "IDNUM" | "ID_NUMBER" => Some(Kind::IdCard),
        "BANK_CARD" | "BANKCARD" | "CARD" => Some(Kind::BankCard),
        "PASSPORT" => Some(Kind::Passport),
        "USCC" | "CREDIT_CODE" => Some(Kind::Uscc),
        "IP" => Some(Kind::Ip),
        "URL" | "LINK" => Some(Kind::Url),
        "IM_ACCOUNT" | "IM" | "WECHAT" | "QQ" | "VX" => Some(Kind::ImAccount),
        "SECURITIES_ACCOUNT" | "FUND_ACCOUNT" => Some(Kind::SecuritiesAccount),
        "OTHER" | "MISC" => Some(Kind::Other),
        _ => None,
    }
}

/// 解析 `labels.json` 内容，返回按标签 id 排列的标签名列表。
///
/// 支持 `["O","B-PERSON",...]` 数组与 `{"0":"O",...}` 对象两种形态。
///
/// # Errors
///
/// JSON 解析失败或形态不支持时报错。
pub fn parse_label_names(json: &str) -> Result<Vec<String>, crate::ner::NerError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| crate::ner::NerError::new(e.to_string()))?;
    match &value {
        serde_json::Value::Array(items) => Ok(items
            .iter()
            .map(|v| v.as_str().unwrap_or_default().to_owned())
            .collect()),
        serde_json::Value::Object(map) => {
            let indexed: HashMap<usize, String> = map
                .iter()
                .filter_map(|(k, v)| Some((k.parse::<usize>().ok()?, v.as_str()?.to_owned())))
                .collect();
            if indexed.is_empty() {
                return Err(crate::ner::NerError::new("labels.json 对象键必须是数字 id"));
            }
            let max = indexed.keys().max().copied().unwrap_or(0);
            Ok((0..=max)
                .map(|i| indexed.get(&i).cloned().unwrap_or_default())
                .collect())
        }
        _ => Err(crate::ner::NerError::new("labels.json 必须是数组或对象")),
    }
}

/// 去掉 `B-`/`I-`/`E-`/`S-` 前缀。
#[must_use]
pub fn strip_bio(label: &str) -> &str {
    label
        .strip_prefix("B-")
        .or_else(|| label.strip_prefix("I-"))
        .or_else(|| label.strip_prefix("E-"))
        .or_else(|| label.strip_prefix("S-"))
        .unwrap_or(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_array_labels() {
        let names = parse_label_names(r#"["O","B-PERSON","I-PERSON","B-ADDRESS"]"#).unwrap();
        assert_eq!(names, vec!["O", "B-PERSON", "I-PERSON", "B-ADDRESS"]);
    }

    #[test]
    fn parses_object_labels() {
        let names = parse_label_names(r#"{"0":"O","2":"B-name","1":"I-name"}"#).unwrap();
        assert_eq!(names, vec!["O", "I-name", "B-name"]);
    }

    #[test]
    fn unknown_labels_skip() {
        assert_eq!(label_to_kind("GAME"), None);
        assert_eq!(label_to_kind("SCENE"), None);
        assert_eq!(label_to_kind("company"), Some(Kind::Org));
    }
}
