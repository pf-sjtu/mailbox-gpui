//! NER 层：切片 → 分桶推理 → BIO 解码 → 偏移回映。
//!
//! 推理后端经 [`ChunkInfer`] trait 注入：生产为 ONNX Runtime + QNN EP
//! （`session` 子模块），测试可注入假实现覆盖切片/解码逻辑。

pub mod chunk;
pub mod decode;
pub mod labels;
#[cfg(feature = "npu")]
pub mod session;

use std::fmt;

use chunk::{ChunkConfig, chunk_text};

use crate::types::Entity;

/// 单桶自检报告。
#[derive(Debug, Clone)]
pub struct BucketReport {
    /// 桶长（128/256/512）。
    pub bucket: usize,
    /// 该桶图是否全部落到 QNN EP（无 CPU 回退节点）。
    pub all_on_qnn: bool,
    /// 回退到 CPU 的节点名（尽力从 ort 日志解析，可能为空）。
    pub fallback_nodes: Vec<String>,
    /// 自检单次推理延迟（毫秒）；未能推理时为 `None`。
    pub latency_ms: Option<f64>,
    /// 提交/推理失败的错误信息。
    pub error: Option<String>,
}

/// NER 层错误。
#[derive(Debug)]
pub struct NerError {
    message: String,
}

impl NerError {
    /// 构造错误。
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for NerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NerError {}

/// 单片段推理后端：输入片段文本（已是桶内窗口），输出片段坐标系下的实体。
pub trait ChunkInfer: Send + Sync {
    /// 对 `chunk_text` 跑一次桶推理；`bucket` 为选定的桶长。
    ///
    /// # Errors
    ///
    /// 推理失败（会话异常/形状不符）返回 [`NerError`]。
    fn infer(&self, chunk_text: &str, bucket: usize) -> Result<Vec<Entity>, NerError>;
}

/// NER 检测器抽象（供 `Detector` 门面持有）。
pub trait NerDetect: Send + Sync {
    /// 对整段文本做 NER，返回原文 char 偏移实体。
    ///
    /// # Errors
    ///
    /// 推理失败（分词/会话/输出解析）返回 [`NerError`]。
    fn detect(&self, text: &str) -> Result<Vec<Entity>, NerError>;
    /// 模型版本串（写入 health/detect 响应）。
    fn model_version(&self) -> &str;
    /// 三桶是否全部落在 QNN EP（无 CPU 回退节点）。
    fn npu_active(&self) -> bool;
    /// 自检报告（每桶 EP 情况与单推理延迟）。
    fn self_test(&self) -> Vec<BucketReport>;
}

/// 通用「切片 + 后端」NER：任何 [`ChunkInfer`] 配上 token 计数器即成完整检测器。
pub struct ChunkedNer {
    cfg: ChunkConfig,
    count: Box<dyn Fn(&str) -> usize + Send + Sync>,
    infer: Box<dyn ChunkInfer>,
    model_version: String,
    npu_active: bool,
    reports: Vec<BucketReport>,
}

impl ChunkedNer {
    /// 组装。
    #[must_use]
    pub fn new(
        cfg: ChunkConfig,
        count: Box<dyn Fn(&str) -> usize + Send + Sync>,
        infer: Box<dyn ChunkInfer>,
        model_version: String,
        npu_active: bool,
        reports: Vec<BucketReport>,
    ) -> Self {
        Self {
            cfg,
            count,
            infer,
            model_version,
            npu_active,
            reports,
        }
    }
}

impl NerDetect for ChunkedNer {
    fn detect(&self, text: &str) -> Result<Vec<Entity>, NerError> {
        let mut out = Vec::new();
        for chunk in chunk_text(text, &self.cfg, &self.count) {
            let slice = &text[crate::types::char_to_byte_offset(text, chunk.start)
                ..crate::types::char_to_byte_offset(text, chunk.end)];
            for mut e in self.infer.infer(slice, chunk.bucket)? {
                let base = u32::try_from(chunk.start).unwrap_or(u32::MAX);
                e.start = e.start.saturating_add(base);
                e.end = e.end.saturating_add(base);
                out.push(e);
            }
        }
        Ok(out)
    }

    fn model_version(&self) -> &str {
        &self.model_version
    }

    fn npu_active(&self) -> bool {
        self.npu_active
    }

    fn self_test(&self) -> Vec<BucketReport> {
        self.reports.clone()
    }
}
