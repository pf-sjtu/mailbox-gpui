//! token 级 BIO 标签解码为实体 span（chunk 内 char 偏移）。
//!
//! 输入为每个 token 的标签（前缀 + 类别）、tokenizer 给出的 char
//! offset、以及 argmax softmax 置信度。特殊符号（CLS/SEP 等 offset
//! 为 `(0,0)` 的 token）直接跳过；实体边界严格落在 token 覆盖的
//! char 边界上，不会切在多字节字符中间。

use crate::ner::labels::label_to_kind;
use crate::types::Kind;

/// BIO 前缀。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bio {
    /// 非实体。
    O,
    /// 实体首 token。
    B,
    /// 实体内部 token。
    I,
    /// 实体尾 token（BIOES 兼容）。
    E,
    /// 单 token 实体（BIOES 兼容）。
    S,
}

/// 一个 token 的解码后标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenLabel {
    /// BIO 前缀。
    pub bio: Bio,
    /// 实体类别；`O` 或未识别标签为 `None`。
    pub kind: Option<Kind>,
}

/// 把标签字符串（如 `B-PERSON`、`O`）解析为 [`TokenLabel`]。
#[must_use]
pub fn parse_label(label: &str) -> TokenLabel {
    if label == "O" || label.is_empty() {
        return TokenLabel {
            bio: Bio::O,
            kind: None,
        };
    }
    let (bio, rest) = if let Some(r) = label.strip_prefix("B-") {
        (Bio::B, r)
    } else if let Some(r) = label.strip_prefix("I-") {
        (Bio::I, r)
    } else if let Some(r) = label.strip_prefix("E-") {
        (Bio::E, r)
    } else if let Some(r) = label.strip_prefix("S-") {
        (Bio::S, r)
    } else {
        // 无前缀标签按 B 处理（部分模型直接输出类别名）。
        (Bio::B, label)
    };
    TokenLabel {
        bio,
        kind: label_to_kind(rest),
    }
}

/// 解码出的一个实体（相对 chunk 的 char 偏移）。
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedEntity {
    /// 起始 char 偏移（含）。
    pub start: usize,
    /// 结束 char 偏移（不含）。
    pub end: usize,
    /// 类别。
    pub kind: Kind,
    /// 置信度（组成 token 的均值）。
    pub score: f32,
}

/// BIO 解码。`labels`/`offsets`/`probs` 三者按 token 一一对应。
///
/// `I-X` 前若无同类的开放实体，按 `B-X` 处理（宽松解码）；
/// `B-X`/`S-X` 总是另起实体，保证相邻同类实体不被误并。
#[must_use]
pub fn decode_bio(
    labels: &[TokenLabel],
    offsets: &[(usize, usize)],
    probs: &[f32],
) -> Vec<DecodedEntity> {
    struct Open {
        kind: Kind,
        start: usize,
        end: usize,
        prob_sum: f32,
        count: f32,
    }

    fn close(out: &mut Vec<DecodedEntity>, open: &mut Option<Open>) {
        if let Some(e) = open.take() {
            out.push(DecodedEntity {
                start: e.start,
                end: e.end,
                kind: e.kind,
                score: if e.count > 0.0 {
                    e.prob_sum / e.count
                } else {
                    0.0
                },
            });
        }
    }

    let mut out = Vec::new();
    let mut open: Option<Open> = None;

    for (i, label) in labels.iter().enumerate() {
        let Some(&(tok_start, tok_end)) = offsets.get(i) else {
            break;
        };
        // 特殊符号 offset 为 (0,0)；空 token 防御性跳过。
        let is_special = tok_start == 0 && tok_end == 0;
        let prob = probs.get(i).copied().unwrap_or(0.0);
        let kind = if is_special { None } else { label.kind };
        let continues = match (label.bio, kind, open.as_ref()) {
            (Bio::I | Bio::E, Some(k), Some(cur)) => k == cur.kind && tok_start <= cur.end,
            _ => false,
        };

        if continues {
            if let Some(cur) = open.as_mut() {
                cur.end = cur.end.max(tok_end);
                cur.prob_sum += prob;
                cur.count += 1.0;
            }
            if label.bio == Bio::E {
                close(&mut out, &mut open);
            }
            continue;
        }
        close(&mut out, &mut open);
        if let (Some(k), false) = (kind, is_special) {
            open = Some(Open {
                kind: k,
                start: tok_start,
                end: tok_end,
                prob_sum: prob,
                count: 1.0,
            });
            if matches!(label.bio, Bio::S | Bio::E) {
                close(&mut out, &mut open);
            }
        }
    }
    close(&mut out, &mut open);
    out
}

/// logits `[seq][labels]` 做 argmax + softmax 置信度（数值稳定版）。
#[must_use]
pub fn argmax_rows(logits: &[f32], label_count: usize) -> (Vec<usize>, Vec<f32>) {
    if label_count == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut ids = Vec::with_capacity(logits.len() / label_count);
    let mut probs = Vec::with_capacity(logits.len() / label_count);
    for row in logits.chunks_exact(label_count) {
        let (best_idx, best_val) = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or((0, 0.0), |(i, v)| (i, *v));
        let mut sum = 0f32;
        for &v in row {
            sum += (v - best_val).exp();
        }
        ids.push(best_idx);
        probs.push(if sum > 0.0 { 1.0 / sum } else { 0.0 });
    }
    (ids, probs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ner::labels::strip_bio;

    fn lbl(s: &str) -> TokenLabel {
        parse_label(s)
    }

    #[test]
    fn bio_basic() {
        // [CLS] 张 三 [SEP] —— 特殊符号跳过。
        let labels = vec![lbl("O"), lbl("B-PERSON"), lbl("I-PERSON"), lbl("O")];
        let offsets = vec![(0, 0), (1, 2), (2, 3), (0, 0)];
        let probs = vec![0.9, 0.8, 0.7, 0.9];
        let out = decode_bio(&labels, &offsets, &probs);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start, out[0].end), (1, 3));
        assert!((out[0].score - 0.75).abs() < 1e-5);
    }

    #[test]
    fn bio_adjacent_b_starts_new_entity() {
        let labels = vec![lbl("B-PERSON"), lbl("B-PERSON")];
        let offsets = vec![(0, 1), (1, 2)];
        let out = decode_bio(&labels, &offsets, &[0.9, 0.9]);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn bio_i_without_b_starts_new_entity() {
        let labels = vec![lbl("I-ORG"), lbl("I-ORG")];
        let offsets = vec![(0, 2), (2, 4)];
        let out = decode_bio(&labels, &offsets, &[0.9, 0.9]);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start, out[0].end), (0, 4));
    }

    #[test]
    fn bio_unknown_label_closes_entity() {
        let labels = vec![lbl("B-PERSON"), lbl("B-GAME"), lbl("B-PERSON")];
        let offsets = vec![(0, 1), (1, 2), (2, 3)];
        let out = decode_bio(&labels, &offsets, &[0.9, 0.9, 0.9]);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn argmax_softmax() {
        let (ids, probs) = argmax_rows(&[0.0, 3.0, 0.0, 0.0, 0.0, 2.0], 3);
        assert_eq!(ids, vec![1, 2]);
        assert!(probs[0] > 0.9);
        assert!(probs[1] > 0.7 && probs[1] < 0.9);
    }

    #[test]
    fn strip_bio_helper() {
        assert_eq!(strip_bio("B-PERSON"), "PERSON");
        assert_eq!(strip_bio("I-ORG"), "ORG");
        assert_eq!(strip_bio("O"), "O");
    }

    #[test]
    fn b5b_bioes_end_and_singleton_keep_adjacent_entities_distinct() {
        let labels = [
            lbl("B-PERSON"),
            lbl("E-PERSON"),
            lbl("S-PERSON"),
            lbl("ORG"),
        ];
        let decoded = decode_bio(&labels, &[(0, 1), (1, 2), (2, 3)], &[0.6, 0.8]);
        assert_eq!(decoded.len(), 2);
        assert_eq!(
            (decoded[0].start, decoded[0].end, decoded[0].kind),
            (0, 2, Kind::Person)
        );
        assert!((decoded[0].score - 0.7).abs() < 1e-5);
        assert_eq!(
            (decoded[1].start, decoded[1].end, decoded[1].kind),
            (2, 3, Kind::Person)
        );
        assert!(decoded[1].score.abs() < f32::EPSILON);
        assert_eq!(labels[3].kind, Some(Kind::Org));
    }
}
