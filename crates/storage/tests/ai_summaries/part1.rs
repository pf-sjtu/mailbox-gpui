use super::*;

#[test]
fn upsert_preserves_adjust_and_reviewed() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let msg = message(account.id, folder.id, "m", 1_000);
    store.insert_message_envelope(&msg).expect("inserts");

    store
        .upsert_message_ai_summary(msg.id, "- a", 1, Some("m1"), false, 100)
        .expect("upsert");
    store
        .adjust_message_importance(msg.id, 2, true)
        .expect("adjust");
    store
        .upsert_message_ai_summary(msg.id, "- b", 4, Some("m2"), true, 200)
        .expect("re-upsert");

    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.status, "done");
    assert_eq!(record.summary, "- b");
    assert_eq!(record.importance, Some(4));
    assert_eq!(record.importance_adjust, 2);
    assert!(record.reviewed);
    assert_eq!(record.attempts, 2);
    assert_eq!(record.model.as_deref(), Some("m2"));
    assert!(record.truncated);
    // 4 + 2 被 clamp 到 5
    assert_eq!(record.effective_importance(), Some(5));
}

#[test]
fn failure_increments_attempts_and_records_error() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let msg = message(account.id, folder.id, "m", 1_000);
    store.insert_message_envelope(&msg).expect("inserts");

    store
        .record_message_ai_failure(msg.id, "boom", 100)
        .expect("failure");
    store
        .record_message_ai_failure(msg.id, "boom2", 200)
        .expect("failure2");
    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.status, "failed");
    assert_eq!(record.attempts, 2);
    assert_eq!(record.last_error.as_deref(), Some("boom2"));
    assert_eq!(record.importance, None);
}

#[test]
fn body_and_summary_candidates_filter_scope() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed(&store);
    let archive = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Archive".to_owned(),
        path: "Archive".to_owned(),
        special_use: Some(SpecialUse::Archive),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&archive).expect("archive inserts");

    let needs_body = message(account.id, inbox.id, "no body", 2_000);
    let has_body = message(account.id, inbox.id, "has body", 1_500);
    let old = message(account.id, inbox.id, "too old", 100);
    let no_date = message(account.id, inbox.id, "no date", 0);
    let mut no_date = no_date;
    no_date.date_epoch = None;
    let in_archive = message(account.id, archive.id, "archived", 3_000);
    let (needs_body_id, has_body_id) = (needs_body.id, has_body.id);
    store
        .insert_message_envelopes(&[needs_body, has_body, old, no_date, in_archive])
        .expect("inserts");
    store
        .set_message_body_ref(has_body_id, "messages/x/body.emlpart")
        .expect("body ref");

    let body_candidates = store
        .list_ai_body_candidates(1_000, 9_999, 9_999, 3, 50)
        .expect("body list");
    assert_eq!(body_candidates, vec![(needs_body_id, account.id, inbox.id)]);

    let summary_candidates = store
        .list_ai_summary_candidates(1_000, 9_999, 9_999, 3, 50)
        .expect("summary list");
    assert_eq!(summary_candidates, vec![has_body_id]);

    // failed 且 attempts 未满 + 冷却期过后重新成为候选
    store
        .record_message_ai_failure(has_body_id, "err", 500)
        .expect("fail");
    assert!(
        store
            .list_ai_summary_candidates(1_000, 501, 501, 3, 50)
            .expect("retry list")
            .contains(&has_body_id)
    );
    // 冷却未过 / attempts 打满后不再候选
    assert!(
        store
            .list_ai_summary_candidates(1_000, 500, 500, 3, 50)
            .expect("cooling")
            .is_empty()
    );
    for at in [600, 700] {
        store
            .record_message_ai_failure(has_body_id, "err", at)
            .expect("fail more");
    }
    assert!(
        store
            .list_ai_summary_candidates(1_000, 9_999, 9_999, 3, 50)
            .expect("exhausted")
            .is_empty()
    );

    let (pending_bodies, pending_summaries, failed) = store
        .count_ai_pending(1_000, 9_999, 9_999, 3)
        .expect("counts");
    assert_eq!(pending_bodies, 1);
    assert_eq!(pending_summaries, 0);
    assert_eq!(failed, 1);
}

#[test]
fn body_failures_have_own_retry_budget_and_summary_stays_eligible() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed(&store);
    let msg = message(account.id, inbox.id, "m", 2_000);
    let msg_id = msg.id;
    store.insert_message_envelope(&msg).expect("inserts");

    // 正文拉取失败（BODY: 前缀）：冷却内/打满后不再作为正文候选
    store
        .record_message_ai_failure(msg_id, "BODY:uid fetch failed", 500)
        .expect("body fail");
    assert!(
        store
            .list_ai_body_candidates(1_000, 500, 500, 3, 50)
            .expect("cooling")
            .is_empty(),
        "BODY: 失败冷却期内不重试"
    );
    assert!(
        store
            .list_ai_body_candidates(1_000, 501, 501, 3, 50)
            .expect("cooled")
            .iter()
            .any(|(id, ..)| *id == msg_id),
        "冷却过后可重试"
    );
    for at in [600, 700] {
        store
            .record_message_ai_failure(msg_id, "BODY:again", at)
            .expect("body fail more");
    }
    assert!(
        store
            .list_ai_body_candidates(1_000, 9_999, 9_999, 3, 50)
            .expect("exhausted")
            .is_empty(),
        "BODY: 失败 attempts 打满后不再重试"
    );
    let record = store
        .message_ai_summary(msg_id)
        .expect("read")
        .expect("row");
    assert_eq!(record.attempts, 3);
    assert_eq!(
        record.last_error.as_deref(),
        Some("BODY:again"),
        "BODY: 前缀保留"
    );

    // 正文随后经其他路径就位（如用户手动打开）：BODY: 失败不消耗 LLM 预算，
    // 直接成为总结候选
    store
        .set_message_body_ref(msg_id, "messages/m/body.emlpart")
        .expect("body ref");
    assert!(
        store
            .list_ai_summary_candidates(1_000, 9_999, 9_999, 3, 50)
            .expect("summary")
            .contains(&msg_id)
    );

    // 阶段切换：LLM 失败时 attempts 从 1 重新计（不被 BODY: 计数耗尽）
    store
        .record_message_ai_failure(msg_id, "llm boom", 800)
        .expect("llm fail");
    let record = store
        .message_ai_summary(msg_id)
        .expect("read")
        .expect("row");
    assert_eq!(record.attempts, 1, "跨阶段失败计数重置");
    assert_eq!(record.last_error.as_deref(), Some("llm boom"));
}

#[test]
fn cleanup_candidates_order_and_threshold() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed(&store);
    let low = message(account.id, inbox.id, "low", 2_000);
    let high = message(account.id, inbox.id, "high", 1_000);
    let reviewed = message(account.id, inbox.id, "reviewed", 3_000);
    let (low_id, high_id, reviewed_id) = (low.id, high.id, reviewed.id);
    store
        .insert_message_envelopes(&[low, high, reviewed])
        .expect("inserts");
    store
        .upsert_message_ai_summary(low_id, "- l", 1, None, false, 10)
        .expect("low");
    store
        .upsert_message_ai_summary(high_id, "- h", 4, None, false, 10)
        .expect("high");
    store
        .upsert_message_ai_summary(reviewed_id, "- r", 0, None, false, 10)
        .expect("reviewed");
    store
        .adjust_message_importance(reviewed_id, 0, true)
        .expect("mark reviewed");

    let candidates = store.list_ai_cleanup_candidates(1, 50).expect("cleanup");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].envelope.id, low_id);
    assert_eq!(candidates[0].importance, 1);
    assert_eq!(candidates[0].summary, "- l");

    // 保留 +2 后 effective=3，超出 threshold=1
    store
        .adjust_message_importance(low_id, 2, true)
        .expect("keep");
    assert!(
        store
            .list_ai_cleanup_candidates(1, 50)
            .expect("after keep")
            .is_empty()
    );

    // 撤销保留（reviewed=false + 回退加分）：重新成为候选
    store
        .adjust_message_importance(low_id, -2, false)
        .expect("unkeep");
    let record = store
        .message_ai_summary(low_id)
        .expect("read")
        .expect("row");
    assert!(!record.reviewed);
    assert_eq!(record.importance_adjust, 0);
    let restored = store.list_ai_cleanup_candidates(1, 50).expect("restored");
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].envelope.id, low_id);

    // threshold=5 时全部 done 且未 reviewed 者入选；reviewed 已标记仍排除
    let all = store.list_ai_cleanup_candidates(5, 50).expect("all");
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].envelope.id, low_id);
    assert_eq!(all[1].envelope.id, high_id);
}

#[test]
fn body_ref_partial_state_and_missing_date_listing() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed(&store);
    let mut msg = message(account.id, inbox.id, "m", 0);
    msg.date_epoch = None;
    store.insert_message_envelope(&msg).expect("inserts");

    store
        .set_message_body_ref_partial(msg.id, "messages/m/body.emlpart", true)
        .expect("partial ref");
    assert_eq!(
        store.message_body_ref_state(msg.id).expect("state"),
        Some(("messages/m/body.emlpart".to_owned(), true))
    );
    let missing = store
        .list_messages_missing_date_with_body(10)
        .expect("missing");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].0, msg.id);

    store
        .set_message_body_ref_partial(msg.id, "messages/m/body.emlpart", false)
        .expect("full ref");
    assert_eq!(
        store.message_body_ref_state(msg.id).expect("state2"),
        Some(("messages/m/body.emlpart".to_owned(), false))
    );

    store
        .update_message_has_attachment(msg.id, true)
        .expect("attachment");
    assert!(store.message_envelope(msg.id).expect("env").has_attachment);
}
