//! 会话线程归一化测试。

use mailbox_core::{compute_thread_id, normalize_thread_subject};
use uuid::Uuid;

#[test]
fn normalizes_reply_and_forward_prefixes() {
    assert_eq!(
        normalize_thread_subject("Re: Fwd: Project Update"),
        "Project Update"
    );
    assert_eq!(normalize_thread_subject("回复: 转发: 报销材料"), "报销材料");
    assert_eq!(normalize_thread_subject("   "), "(no subject)");
}

#[test]
fn computes_stable_thread_id_from_account_subject_and_participant() {
    let account_id = Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid parses");

    let first = compute_thread_id(account_id, "Re: Project Update", "Alice@Example.com");
    let second = compute_thread_id(account_id, "project update", "alice@example.com");
    let unrelated = compute_thread_id(account_id, "Project Update", "bob@example.com");

    assert_eq!(first, second);
    assert_ne!(first, unrelated);
}
