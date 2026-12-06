//! 管道级测试：跨片段实体合并、确定性、degraded 路径。
//! NER 用 trait 注入假实现，不依赖真实模型。

use mailbox_deid::ner::chunk::ChunkConfig;
use mailbox_deid::ner::{BucketReport, ChunkInfer, ChunkedNer, NerDetect, NerError};
use mailbox_deid::types::{Entity, Kind};
use mailbox_deid::{DetectOpts, Detector};

/// 假推理后端：找「张伟」整体报 PERSON（完整实体），另把孤立「张」
/// 也报 PERSON（模拟模型把边界处半个姓名识别为实体的情形）。
struct FakeInfer;

impl ChunkInfer for FakeInfer {
    fn infer(&self, chunk_text: &str, _bucket: usize) -> Result<Vec<Entity>, NerError> {
        let mut out = Vec::new();
        for (byte_idx, _) in chunk_text.match_indices("张伟") {
            let start = chunk_text[..byte_idx].chars().count();
            out.push(Entity::ner(
                u32::try_from(start).unwrap(),
                u32::try_from(start + 2).unwrap(),
                Kind::Person,
                "张伟".to_owned(),
                0.9,
            ));
        }
        // 孤立「张」（后一字不是「伟」）视作半个姓名实体。
        let chars: Vec<char> = chunk_text.chars().collect();
        for i in 0..chars.len() {
            if chars[i] == '张' && chars.get(i + 1) != Some(&'伟') {
                out.push(Entity::ner(
                    u32::try_from(i).unwrap(),
                    u32::try_from(i + 1).unwrap(),
                    Kind::Person,
                    "张".to_owned(),
                    0.6,
                ));
            }
        }
        Ok(out)
    }
}

fn fake_ner() -> Box<dyn NerDetect> {
    Box::new(ChunkedNer::new(
        ChunkConfig {
            buckets: [64, 128, 256],
            overlap_tokens: 16,
        },
        Box::new(|s: &str| s.chars().count()),
        Box::new(FakeInfer),
        "fake-1.0".to_owned(),
        true,
        Vec::<BucketReport>::new(),
    ))
}

#[test]
fn cross_boundary_name_merged_to_single_span() {
    // 3000 字符样本（每 50 字一句），桶 64/128/256 → cap 254 token，
    // 每 chunk 装 5 句（250），片段边界落在 250 的倍数处。
    let mut text = String::new();
    for _ in 0..60 {
        text.push_str(&"的".repeat(49));
        text.push('。');
    }
    assert_eq!(text.chars().count(), 3000);
    // 「张伟」放在片段边界 250 上：张=char249（前片段尾），伟=char250（后片段头）。
    // 全文均为 3 字节汉字，char 249..251 ↔ byte 747..753。
    text.replace_range(747..753, "张伟");

    let detector = Detector::with_ner(fake_ner());
    let result = detector.detect(&text, &DetectOpts::default());
    assert!(!result.degraded);

    let persons: Vec<_> = result
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Person)
        .collect();
    assert_eq!(persons.len(), 1, "跨边界姓名应合并为单一 span: {persons:?}");
    assert_eq!((persons[0].start, persons[0].end), (249, 251));
    assert_eq!(persons[0].text, "张伟");
}

#[test]
fn deterministic_same_input_same_output() {
    let text = "请联系张三 13800138000，邮箱 a@b.co";
    let detector = Detector::with_ner(fake_ner());
    let a = detector.detect(text, &DetectOpts::default());
    let b = detector.detect(text, &DetectOpts::default());
    assert_eq!(a.entities, b.entities);
}

#[test]
fn degraded_without_ner() {
    let detector = Detector::rules_only();
    let result = detector.detect("电话 13800138000", &DetectOpts::default());
    assert!(result.degraded);
    assert!(!result.npu_active);
    assert_eq!(result.entities.len(), 1);
    assert_eq!(result.entities[0].kind, Kind::Phone);
}

#[test]
fn detect_respects_categories_and_min_score() {
    let detector = Detector::with_ner(fake_ner());
    let text = "张伟 13800138000";
    let result = detector.detect(
        text,
        &DetectOpts {
            categories: Some(vec![Kind::Phone]),
            min_score: 0.5,
        },
    );
    assert_eq!(result.entities.len(), 1);
    assert_eq!(result.entities[0].kind, Kind::Phone);
}

struct FailedInference;

impl ChunkInfer for FailedInference {
    fn infer(&self, _: &str, _: usize) -> Result<Vec<Entity>, NerError> {
        Err(NerError::new("synthetic backend error"))
    }
}

#[test]
fn b5c_failed_ner_inference_retains_rule_results_and_reports_degraded() {
    let text = "联络 test@example.test 或 13800138000";
    let engine = ChunkedNer::new(
        ChunkConfig::with_buckets(&[128]),
        Box::new(|text| text.chars().count()),
        Box::new(FailedInference),
        "fixture-model".to_owned(),
        false,
        Vec::new(),
    );
    let opts = DetectOpts::default();
    let degraded = Detector::with_ner(Box::new(engine)).detect(text, &opts);
    let expected = Detector::rules_only().detect(text, &opts);
    assert!(degraded.degraded);
    assert!(!degraded.npu_active);
    assert_eq!(degraded.model_version, "fixture-model");
    assert_eq!(degraded.entities, expected.entities);
    assert!(
        degraded
            .entities
            .iter()
            .any(|item| item.kind == Kind::Email)
    );
    assert!(
        degraded
            .entities
            .iter()
            .any(|item| item.kind == Kind::Phone)
    );
}
