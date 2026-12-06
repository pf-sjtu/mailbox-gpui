//! `mailbox-deid`：独立本地文本 PII 检测库。
//!
//! 两层检测：[`rules`] 规则层（零模型，正则 + 校验位）与 [`ner`] NER 层
//! （ONNX Runtime + QNN EP / Hexagon NPU，可选）。[`Detector`] 门面把两层
//! 结果交给 [`merge`] 裁决，输出按 `start` 升序、互不重叠的实体 span。
//! 所有偏移为 Unicode 标量（char）偏移、左闭右开。
//!
//! 本 crate 不依赖任何 `mailbox-*` 业务 crate，可被任意本地应用复用。

pub mod merge;
pub mod ner;
pub mod rules;
pub mod types;

use ner::NerDetect;
use types::{Entity, Kind};

/// 检测参数。
#[derive(Debug, Clone)]
pub struct DetectOpts {
    /// 非空时仅返回列出的类别；`None`/空表 = 全部类别。
    pub categories: Option<Vec<Kind>>,
    /// NER 结果低于该分数丢弃；默认 0.5。
    pub min_score: f32,
}

impl Default for DetectOpts {
    fn default() -> Self {
        Self {
            categories: None,
            min_score: 0.5,
        }
    }
}

/// 检测结果：实体列表 + 服务降级标志。
#[derive(Debug, Clone)]
pub struct DetectResult {
    /// 按 `start` 升序、互不重叠的实体 span。
    pub entities: Vec<Entity>,
    /// `true` 表示 NER 层不可用，仅规则层结果。
    pub degraded: bool,
    /// NER 三桶是否全部落 QNN EP（无 NER 时为 `false`）。
    pub npu_active: bool,
    /// 模型版本串；无 NER 时为空串。
    pub model_version: String,
}

/// 检测器门面：规则层恒在，NER 层可选。
pub struct Detector {
    ner: Option<Box<dyn NerDetect>>,
}

impl Detector {
    /// 仅规则层（NER 缺失 → `degraded`）。
    #[must_use]
    pub fn rules_only() -> Self {
        Self { ner: None }
    }

    /// 规则 + NER。
    #[must_use]
    pub fn with_ner(ner: Box<dyn NerDetect>) -> Self {
        Self { ner: Some(ner) }
    }

    /// NER 是否可用。
    #[must_use]
    pub fn has_ner(&self) -> bool {
        self.ner.is_some()
    }

    /// 模型版本串。
    #[must_use]
    pub fn model_version(&self) -> &str {
        self.ner.as_ref().map_or("", |n| n.model_version())
    }

    /// 三桶是否全部落 QNN EP。
    #[must_use]
    pub fn npu_active(&self) -> bool {
        self.ner.as_ref().is_some_and(|n| n.npu_active())
    }

    /// NER 自检报告（无 NER 时为空）。
    #[must_use]
    pub fn self_test(&self) -> Vec<ner::BucketReport> {
        self.ner.as_ref().map_or_else(Vec::new, |n| n.self_test())
    }

    /// 检测入口：规则层 + NER 层结果合并。
    #[must_use]
    pub fn detect(&self, text: &str, opts: &DetectOpts) -> DetectResult {
        let dbg = std::env::var_os("DEID_TIME").is_some();
        let t0 = std::time::Instant::now();
        let mut all = rules::detect_rules(text);
        if dbg {
            eprintln!("deid-time rules: {:?}", t0.elapsed());
        }
        let mut degraded = true;
        if let Some(ner) = &self.ner {
            match ner.detect(text) {
                Ok(entities) => {
                    all.extend(entities);
                    degraded = false;
                }
                Err(error) => {
                    // NER 推理失败：降级为纯规则，不回显文本。
                    tracing::warn!(error = %error, "NER 推理失败，本次仅返回规则层结果");
                }
            }
        }
        if dbg {
            eprintln!("deid-time ner: {:?}", t0.elapsed());
        }
        let entities = merge::merge_entities(
            text,
            all,
            &merge::MergeOpts {
                categories: opts.categories.clone(),
                min_score: opts.min_score,
            },
        );
        if dbg {
            eprintln!("deid-time merge-done: {:?}", t0.elapsed());
        }
        DetectResult {
            entities,
            degraded,
            npu_active: self.npu_active(),
            model_version: self.model_version().to_owned(),
        }
    }
}
