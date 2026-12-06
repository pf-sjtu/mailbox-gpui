//! 撰写草稿策略测试。

use mailbox_core::{DraftAutosavePolicy, LargeAttachmentDecision, LargeAttachmentPolicy};
use std::time::Duration;

#[test]
fn autosave_policy_saves_changed_drafts_after_interval() {
    let policy = DraftAutosavePolicy::default();

    assert!(policy.should_save(Duration::from_secs(30), true));
    assert!(!policy.should_save(Duration::from_secs(29), true));
    assert!(!policy.should_save(Duration::from_secs(30), false));
}

#[test]
fn large_attachment_policy_warns_and_blocks_by_total_size() {
    let policy = LargeAttachmentPolicy {
        warning_threshold_bytes: 10,
        hard_limit_bytes: 20,
    };

    assert_eq!(policy.evaluate([4_u64, 5]), LargeAttachmentDecision::Direct);
    assert_eq!(
        policy.evaluate([6_u64, 5]),
        LargeAttachmentDecision::Warn { total_bytes: 11 }
    );
    assert_eq!(
        policy.evaluate([12_u64, 9]),
        LargeAttachmentDecision::Block { total_bytes: 21 }
    );
}
