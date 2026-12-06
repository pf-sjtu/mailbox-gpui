//! 规则层与 NER 层结果的合并裁决。
//!
//! 顺序：`categories` 过滤 → `min_score` 过滤 → 重叠裁决（规则优先）
//! → 同类相邻/嵌套合并为最大覆盖 → 按 `start` 升序输出且互不重叠。

use std::collections::HashSet;

use crate::types::{Detector, Entity, Kind, char_slice};

/// 合并参数（由 `DetectOpts` 展开传入）。
#[derive(Debug, Clone, Default)]
pub struct MergeOpts {
    /// 非空时仅保留列出的类别。
    pub categories: Option<Vec<Kind>>,
    /// NER 结果低于该分数丢弃；规则层恒为 1.0 不受影响。
    pub min_score: f32,
}

/// 合并入口。`entities` 为规则 + NER 混合输入（顺序无关）。
#[must_use]
pub fn merge_entities(text: &str, entities: Vec<Entity>, opts: &MergeOpts) -> Vec<Entity> {
    let allowed: Option<HashSet<Kind>> = opts
        .categories
        .as_ref()
        .map(|cats| cats.iter().copied().collect());

    let mut sorted: Vec<Entity> = entities
        .into_iter()
        .filter(|e| allowed.as_ref().is_none_or(|set| set.contains(&e.kind)))
        .filter(|e| e.score >= opts.min_score)
        .filter(|e| e.start < e.end)
        .collect();

    // start 升序；同 start 时规则在前、分高者在前、覆盖长者在前。
    sorted.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then(detector_rank(a).cmp(&detector_rank(b)))
            .then(b.score.total_cmp(&a.score))
            .then(b.end.cmp(&a.end))
    });

    let mut out: Vec<Entity> = Vec::new();
    for entity in sorted {
        match out.last_mut() {
            // 同类重叠或首尾相接 → 合并为最大覆盖。
            Some(last) if entity.start <= last.end && entity.kind == last.kind => {
                merge_same_kind(text, last, &entity);
            }
            // 不同类严格重叠 → 按优先级裁决。
            Some(last) if entity.start < last.end => {
                if wins_over(&entity, last) {
                    *last = entity;
                }
                // 否则丢弃当前实体（last 优先）。
            }
            _ => out.push(entity),
        }
    }
    out
}

/// 规则层优先于 NER 的排序键。
fn detector_rank(e: &Entity) -> u8 {
    match e.detector {
        Detector::Rule => 0,
        Detector::Ner => 1,
    }
}

/// 两个不同类别实体重叠时，`a` 是否应替换已接受的 `b`。
fn wins_over(a: &Entity, b: &Entity) -> bool {
    match (a.detector, b.detector) {
        (Detector::Rule, Detector::Ner) => true,
        (Detector::Ner, Detector::Rule) => false,
        _ => {
            // 同层重叠：分高者优先，平分取覆盖更长者。
            a.score
                .total_cmp(&b.score)
                .then_with(|| (a.end - a.start).cmp(&(b.end - b.start)))
                .is_gt()
        }
    }
}

/// 同类重叠/相邻实体合并：覆盖扩到两者并集，score 取大者，
/// 保留 `a` 的 detector；`split` 越界则清零。
fn merge_same_kind(text: &str, a: &mut Entity, b: &Entity) {
    a.score = a.score.max(b.score);
    let new_end = a.end.max(b.end);
    if new_end == a.end {
        return; // b 被 a 完全覆盖
    }
    a.end = new_end;
    char_slice(text, a.start as usize, a.end as usize).clone_into(&mut a.text);
    // 结构化切分点仅在仍落在合并后 span 内时保留。
    if a.split > a.end || a.split < a.start {
        a.split = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(start: u32, end: u32, kind: Kind, text: &str) -> Entity {
        Entity::rule(start, end, kind, text.to_owned(), 0)
    }

    fn ner(start: u32, end: u32, kind: Kind, text: &str, score: f32) -> Entity {
        Entity::ner(start, end, kind, text.to_owned(), score)
    }

    fn opts() -> MergeOpts {
        MergeOpts {
            categories: None,
            min_score: 0.5,
        }
    }

    #[test]
    fn rule_wins_over_overlapping_ner() {
        // spec 场景：NER 把 13800138000 标成 OTHER，规则标 PHONE → 只留 PHONE。
        let text = "电话13800138000";
        let entities = vec![
            ner(2, 13, Kind::Other, "13800138000", 0.9),
            rule(2, 13, Kind::Phone, "13800138000"),
        ];
        let merged = merge_entities(text, entities, &opts());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].kind, Kind::Phone);
        assert_eq!(merged[0].detector, Detector::Rule);
    }

    #[test]
    fn same_kind_nested_and_adjacent_merge() {
        // 嵌套：[3,6) 与 [4,5) → [3,6)；相邻 [6,9) 同类 → 并入 [3,9)。
        let text = "abcdefghi";
        let entities = vec![
            ner(3, 6, Kind::Person, "def", 0.8),
            ner(4, 5, Kind::Person, "e", 0.9),
            ner(6, 9, Kind::Person, "ghi", 0.7),
        ];
        let merged = merge_entities(text, entities, &opts());
        assert_eq!(merged.len(), 1);
        assert_eq!((merged[0].start, merged[0].end), (3, 9));
        assert_eq!(merged[0].text, "defghi");
        assert!((merged[0].score - 0.9).abs() < f32::EPSILON);
    }

    #[test]
    fn min_score_filters_ner() {
        let text = "张三和李四";
        let entities = vec![
            ner(0, 2, Kind::Person, "张三", 0.49),
            ner(3, 5, Kind::Person, "李四", 0.9),
        ];
        let merged = merge_entities(text, entities, &opts());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].text, "李四");
    }

    #[test]
    fn categories_filter() {
        let text = "张三 13800138000 a@b.com";
        let entities = vec![
            ner(0, 2, Kind::Person, "张三", 0.9),
            rule(3, 14, Kind::Phone, "13800138000"),
            rule(15, 21, Kind::Email, "a@b.com"),
        ];
        let filter = MergeOpts {
            categories: Some(vec![Kind::Phone, Kind::Email]),
            min_score: 0.5,
        };
        let merged = merge_entities(text, entities, &filter);
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().all(|e| e.kind != Kind::Person));
    }

    #[test]
    fn output_sorted_and_non_overlapping() {
        let text = "aXbYcZ";
        let entities = vec![
            ner(4, 6, Kind::Org, "cZ", 0.9),
            ner(0, 2, Kind::Person, "aX", 0.8),
        ];
        let merged = merge_entities(text, entities, &opts());
        assert_eq!(
            merged.iter().map(|e| (e.start, e.end)).collect::<Vec<_>>(),
            vec![(0, 2), (4, 6)]
        );
    }

    #[test]
    fn higher_score_ner_wins_same_layer_overlap() {
        let text = "abcdef";
        let entities = vec![
            ner(0, 4, Kind::Org, "abcd", 0.6),
            ner(1, 6, Kind::Person, "bcdef", 0.95),
        ];
        let merged = merge_entities(text, entities, &opts());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].kind, Kind::Person);
    }
}
