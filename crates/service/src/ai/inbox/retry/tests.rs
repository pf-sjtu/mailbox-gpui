use super::*;

fn context(revision: u64) -> RetryContext {
    RetryContext {
        job_id: Uuid::new_v4(),
        revision,
    }
}

fn sample_outputs() -> BatchOutputs {
    vec![
        Some(LlmSummaryPayload {
            overview: "已完成".into(),
            items: vec![],
        }),
        None,
    ]
}

#[test]
fn retry_slot_drops_cancelled_and_mismatched_batches() {
    let key = [1; 32];
    let other = [2; 32];
    for (retry_key, cancelled, reused) in [
        (key, false, true),
        (key, true, false),
        (other, false, false),
    ] {
        let mut slot = RetrySlot::new();
        let original = context(0);
        assert!(slot.claim(original).unwrap().is_none());
        slot.save_failure(original, key, sample_outputs());
        let claimed = slot.claim(context(0)).unwrap();
        let outputs = reusable_outputs(claimed, retry_key, 2, |id| {
            assert_eq!(id, original.job_id);
            cancelled
        });
        assert_eq!(outputs.is_some(), reused);
        if let Some(outputs) = outputs {
            assert_eq!(outputs[0].as_ref().unwrap().overview, "已完成");
            assert!(outputs[1].is_none());
        }
        assert!(slot.failed.is_none());
    }
}

#[test]
fn lock_and_new_owner_reject_late_writes() {
    let key = [1; 32];
    let mut slot = RetrySlot::new();
    let first = context(0);
    slot.claim(first).unwrap();
    slot.save_failure(first, key, sample_outputs());
    let next = context(0);
    assert!(slot.claim(next).unwrap().is_some());
    slot.save_failure(first, key, sample_outputs());
    assert!(slot.failed.is_none());

    slot.save_failure(next, key, sample_outputs());
    assert!(slot.failed.is_some());
    slot.invalidate();
    assert!(slot.failed.is_none());
    slot.save_failure(next, key, sample_outputs());
    assert!(slot.claim(next).is_err());
    assert!(slot.claim(context(1)).unwrap().is_none());
}

#[test]
fn batch_retry_key_tracks_executable_input_and_privacy_context() {
    let mut config = AppConfig::default();
    let mut deid = DeidSession::passthrough();
    let mut scope = InboxSummaryScope {
        account_ids: vec![Uuid::new_v4()],
        configuration_sha256: summary_configuration_hash(&config).unwrap(),
        read_since_epoch: 100,
        utc_offset_secs: 0,
        data_snapshot_epoch: 200,
        deid_policy_version: None,
    };
    let first_request = build_batch_request(&config, "model", 1, 1, "[m1] 输入一");
    let changed_request = build_batch_request(&config, "model", 1, 1, "[m1] 输入二");
    let tool = inbox_summary_submit_tool();
    let key = |scope: &InboxSummaryScope,
               config: &AppConfig,
               request: &LlmChatRequest,
               deid: &DeidSession| {
        batch_retry_key(
            scope,
            config,
            &[],
            std::slice::from_ref(request),
            &tool,
            deid,
            None,
        )
        .unwrap()
    };
    let first = key(&scope, &config, &first_request, &deid);
    scope.read_since_epoch += 60;
    scope.data_snapshot_epoch += 60;
    assert_eq!(first, key(&scope, &config, &first_request, &deid));
    assert_ne!(first, key(&scope, &config, &changed_request, &deid));
    deid.model_version = "deid-v2".into();
    let new_model = key(&scope, &config, &first_request, &deid);
    assert_ne!(first, new_model);
    deid.policy_version = "rules2+deid-v2+merge1".into();
    let cold = key(&scope, &config, &first_request, &deid);
    deid.model_version.clear();
    assert_eq!(cold, key(&scope, &config, &first_request, &deid));
    deid.originals
        .insert(("PERSON".into(), 1), "新的人名".into());
    let changed_originals = key(&scope, &config, &first_request, &deid);
    assert_ne!(cold, changed_originals);
    config.app_lock.enabled = true;
    let new_lock = key(&scope, &config, &first_request, &deid);
    assert_ne!(changed_originals, new_lock);
    scope.account_ids.push(Uuid::new_v4());
    assert_ne!(new_lock, key(&scope, &config, &first_request, &deid));
}
