//! NER 引擎自愈包装：连续推理失败达到阈值后后台重建会话并热替换。
//!
//! 动机：ort/QNN 会话在长跑中可能因驱动级原因（如系统休眠唤醒、
//! NPU 上下文失效）永久损坏——会话级 `npu_active` 标志仍为 true，
//! 但逐请求推理全错，health 依然绿色，外部托管方无从感知。
//! 此处按失败计数触发后台 `load_engine` 重建，成功后原子换入。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;

use mailbox_deid::ner::session::{NerConfig, load_engine};
use mailbox_deid::ner::{BucketReport, ChunkedNer, NerDetect, NerError};
use mailbox_deid::types::Entity;
use tracing::{error, info, warn};

/// 连续推理失败多少次后触发后台重建。
const REBUILD_THRESHOLD: u32 = 3;

/// 与重建线程共享的可变状态。
struct Shared {
    inner: RwLock<ChunkedNer>,
    cfg: NerConfig,
    failures: AtomicU32,
    rebuilding: AtomicBool,
}

/// 可自愈的 NER 引擎：持有当前 [`ChunkedNer`] 与重建所需配置。
pub struct SelfHealingNer {
    shared: Arc<Shared>,
}

impl SelfHealingNer {
    /// 包装已加载的引擎与它的加载配置（供重建复用）。
    #[must_use]
    pub fn new(inner: ChunkedNer, cfg: NerConfig) -> Self {
        Self {
            shared: Arc::new(Shared {
                inner: RwLock::new(inner),
                cfg,
                failures: AtomicU32::new(0),
                rebuilding: AtomicBool::new(false),
            }),
        }
    }

    /// 记录一次失败并按需触发后台重建。
    fn note_failure(&self) {
        let streak = self.shared.failures.fetch_add(1, Ordering::Relaxed) + 1;
        if streak >= REBUILD_THRESHOLD {
            self.kick_rebuild();
        }
    }

    /// 触发一次后台重建（只让一个重建线程在飞）。
    /// 除推理失败外，健康轮询发现降级时同样触发——fail-closed 客户端在
    /// `npu_active=false` 后不再发 detect，仅靠 detect 驱动重建会永久卡死。
    fn kick_rebuild(&self) {
        if self
            .shared
            .rebuilding
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || {
            info!("NER 后台重建会话");
            match load_engine(&shared.cfg) {
                Ok(engine) => {
                    *shared
                        .inner
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = engine;
                    shared.failures.store(0, Ordering::Relaxed);
                    info!("NER 会话重建完成，已热替换");
                }
                Err(e) => {
                    error!(error = %e, "NER 会话重建失败，保持 degraded");
                }
            }
            shared.rebuilding.store(false, Ordering::Release);
        });
    }
}

impl NerDetect for SelfHealingNer {
    fn detect(&self, text: &str) -> Result<Vec<Entity>, NerError> {
        let result = self
            .shared
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .detect(text);
        match &result {
            Ok(_) => {
                self.shared.failures.store(0, Ordering::Relaxed);
            }
            Err(e) => {
                warn!(error = %e, "NER 推理失败");
                self.note_failure();
            }
        }
        result
    }

    fn model_version(&self) -> &str {
        self.shared.cfg.model_version.as_str()
    }

    fn npu_active(&self) -> bool {
        // 失败计数达阈值（重建中）时对 health 也如实降级。
        let active = self.shared.failures.load(Ordering::Relaxed) < REBUILD_THRESHOLD
            && self
                .shared
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .npu_active();
        // 健康轮询驱动自愈：客户端在降级后只查 health 不再发 detect，
        // 重建触发不能依赖下一次 detect 失败。
        if !active {
            self.kick_rebuild();
        }
        active
    }

    fn self_test(&self) -> Vec<BucketReport> {
        self.shared
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .self_test()
    }
}

#[cfg(test)]
#[path = "heal_tests.rs"]
mod tests;
