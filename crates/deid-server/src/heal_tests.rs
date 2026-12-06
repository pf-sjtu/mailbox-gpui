use super::*;
use mailbox_deid::ner::{ChunkInfer, chunk::ChunkConfig};
use std::{sync::atomic::AtomicUsize, time::Duration};

struct IntermittentInference(AtomicUsize);

impl ChunkInfer for IntermittentInference {
    fn infer(&self, _: &str, _: usize) -> Result<Vec<Entity>, NerError> {
        let attempt = self.0.fetch_add(1, Ordering::Relaxed);
        if matches!(attempt, 0 | 2..=4) {
            Err(NerError::new("synthetic inference failure"))
        } else {
            Ok(Vec::new())
        }
    }
}

#[tokio::test]
async fn b5c_consecutive_ner_failures_degrade_health_and_failed_rebuild_keeps_engine() {
    let sandbox = tempfile::tempdir().unwrap();
    let report = BucketReport {
        bucket: 128,
        all_on_qnn: true,
        fallback_nodes: Vec::new(),
        latency_ms: Some(5.0),
        error: None,
    };
    let config = NerConfig {
        model_dir: sandbox.path().to_owned(),
        ort_dylib: sandbox.path().join("missing-runtime.dll"),
        qnn_backend: sandbox.path().join("missing-htp.dll"),
        model_version: "fixture-model".to_owned(),
        model_suffix: String::new(),
        require_npu: true,
        buckets: vec![128],
    };
    let engine = ChunkedNer::new(
        ChunkConfig::with_buckets(&config.buckets),
        Box::new(|text| text.chars().count()),
        Box::new(IntermittentInference(AtomicUsize::new(0))),
        config.model_version.clone(),
        true,
        vec![report],
    );
    let healing = SelfHealingNer::new(engine, config);
    assert_eq!(healing.model_version(), "fixture-model");
    assert_eq!(healing.self_test()[0].bucket, 128);

    assert!(healing.detect("fixture").is_err());
    assert!(healing.detect("fixture").unwrap().is_empty());
    for _ in 0..2 {
        assert!(healing.detect("fixture").is_err());
        assert!(healing.npu_active());
    }
    assert!(healing.detect("fixture").is_err());
    assert!(!healing.npu_active());
    tokio::time::timeout(Duration::from_secs(3), async {
        while healing.shared.rebuilding.load(Ordering::Acquire) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(healing.shared.failures.load(Ordering::Acquire), 3);
    assert!(healing.detect("fixture").unwrap().is_empty());
    assert!(healing.npu_active());
    assert!(healing.self_test()[0].all_on_qnn);
}
