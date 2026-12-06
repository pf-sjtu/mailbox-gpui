use super::*;

#[test]
fn revert_created_at_backfill_restores_null_and_resets_attempts() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);

    // 被污染行：date_epoch 恰等于 created_at epoch 且有已判死 BODY: 失败记录。
    let mut polluted = message(account.id, folder.id, "polluted", 0);
    polluted.date_epoch = None;
    store
        .insert_message_envelope(&polluted)
        .expect("inserts polluted");
    store
        .set_message_created_at(polluted.id, "2020-01-01 00:00:00")
        .expect("created_at set");
    store
        .update_message_date_epoch(polluted.id, 1_577_836_800)
        .expect("polluted date written");
    for _ in 0..3 {
        store
            .record_message_ai_failure(polluted.id, "BODY:uid not found", 100)
            .expect("failure recorded");
    }

    // 对照 1：date_epoch == created_at 但无失败记录（真实邮件可能恰在
    // 入库同一秒发送）→ 不动。
    let mut coincidence = message(account.id, folder.id, "coincidence", 0);
    coincidence.date_epoch = None;
    store
        .insert_message_envelope(&coincidence)
        .expect("inserts coincidence");
    store
        .set_message_created_at(coincidence.id, "2020-01-01 00:00:00")
        .expect("created_at set");
    store
        .update_message_date_epoch(coincidence.id, 1_577_836_800)
        .expect("date written");

    // 对照 2：有失败记录但 date_epoch != created_at → 不动。
    let normal = message(account.id, folder.id, "normal", 5_000);
    store.insert_message_envelope(&normal).expect("inserts");
    store
        .record_message_ai_failure(normal.id, "BODY:x", 100)
        .expect("failure recorded");

    assert_eq!(
        store.revert_created_at_backfilled_dates_batch(100).unwrap(),
        Some(1)
    );
    assert_eq!(
        store.revert_created_at_backfilled_dates_batch(100).unwrap(),
        None
    );

    // 污染行恢复 NULL，且失败记录计数清零（重新获得远端回填资格）。
    assert_eq!(
        store
            .message_envelope(polluted.id)
            .expect("envelope")
            .date_epoch,
        None
    );
    let record = store
        .message_ai_summary(polluted.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.attempts, 0);
    assert_eq!(record.updated_at_epoch, 0);

    // 对照行均不受影响。
    assert_eq!(
        store
            .message_envelope(coincidence.id)
            .expect("envelope")
            .date_epoch,
        Some(1_577_836_800)
    );
    assert_eq!(
        store
            .message_envelope(normal.id)
            .expect("envelope")
            .date_epoch,
        Some(5_000)
    );

    // 幂等：再跑不再有任何行命中。
    assert_eq!(
        store
            .revert_created_at_backfilled_dates_batch(100)
            .expect("rerun"),
        None
    );
}

#[test]
fn created_at_reset_advances_past_non_matches_and_resumes_after_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (account, folder) = seed(&store);
    let mut first = message(account.id, folder.id, "true date", 100);
    let mut second = message(account.id, folder.id, "old fallback", 1_577_836_800);
    first.id = uuid::Uuid::from_u128(1);
    second.id = uuid::Uuid::from_u128(2);
    for envelope in [&first, &second] {
        store.insert_message_envelope(envelope).unwrap();
        store
            .set_message_created_at(envelope.id, "2020-01-01 00:00:00")
            .unwrap();
        store
            .record_message_ai_failure(envelope.id, "BODY:test", 100)
            .unwrap();
    }
    assert_eq!(
        store.revert_created_at_backfilled_dates_batch(1).unwrap(),
        Some(0)
    );
    assert_eq!(
        store.message_envelope(second.id).unwrap().date_epoch,
        Some(1_577_836_800)
    );
    let body_ref = "messages/fixture/body.eml";
    store.set_message_body_ref(second.id, body_ref).unwrap();
    store
        .commit_date_repair_batch(Vec::new(), &second.id.to_string())
        .unwrap();
    drop(store);

    let store = MailboxStore::open(&path).unwrap();
    let admin = rusqlite::Connection::open(&path).unwrap();
    admin
        .execute_batch(
            "CREATE TRIGGER abort_attempt_reset BEFORE UPDATE OF attempts ON message_ai_summaries
             BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
        )
        .unwrap();
    assert!(store.revert_created_at_backfilled_dates_batch(1).is_err());
    assert_eq!(
        store.message_envelope(second.id).unwrap().date_epoch,
        Some(1_577_836_800)
    );
    assert_eq!(
        store
            .message_ai_summary(second.id)
            .unwrap()
            .unwrap()
            .attempts,
        1
    );
    admin
        .execute_batch("DROP TRIGGER abort_attempt_reset")
        .unwrap();
    assert_eq!(
        store.revert_created_at_backfilled_dates_batch(1).unwrap(),
        Some(1)
    );
    assert_eq!(
        store.revert_created_at_backfilled_dates_batch(1).unwrap(),
        None
    );
    assert_eq!(
        store.message_envelope(first.id).unwrap().date_epoch,
        Some(100)
    );
    assert_eq!(store.message_envelope(second.id).unwrap().date_epoch, None);
    assert_eq!(
        store.next_date_repair_batch(1).unwrap(),
        vec![(second.id.to_string(), body_ref.to_owned())]
    );
    assert_eq!(
        store
            .message_ai_summary(second.id)
            .unwrap()
            .unwrap()
            .attempts,
        0
    );
}

// ---------------------------------------------------------------- Jev 先验评分

/// 信封级 Jev 评分写入后，正文到手会进入「正文级」二次评分候选。
#[test]
fn jev_envelope_then_body_stage_upgrades() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let msg = message(account.id, folder.id, "m", 1_000);
    store.insert_message_envelope(&msg).expect("inserts");

    // 无正文：信封级候选。
    let candidates = store.list_jev_grade_candidates(50).expect("candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].1, mailbox_storage::JevGradeStage::Envelope);

    let written = store
        .upsert_message_jev_grade(msg.id, 2, "jev_envelope", Some("typesafe/jev"), false, 100)
        .expect("jev write");
    assert!(written, "首次写入必须成功");
    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.status, "done");
    assert_eq!(record.importance, Some(2));
    assert_eq!(record.grade_source.as_deref(), Some("jev_envelope"));
    assert!(record.is_jev_sourced());
    assert_eq!(record.attempts, 0, "Jev 不消耗 LLM 重试预算");
    assert_eq!(record.summary, "", "Jev 不产生文字总结");

    // 正文就位前，不得重复入选（避免空转）。
    assert!(store.list_jev_grade_candidates(50).expect("c").is_empty());

    // 正文就位 → 正文级候选，二次评分覆盖并升级来源。
    store
        .set_message_body_ref(msg.id, "messages/m/body.emlpart")
        .expect("body ref");
    let candidates = store.list_jev_grade_candidates(50).expect("candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].1, mailbox_storage::JevGradeStage::Body);
    assert!(
        store
            .upsert_message_jev_grade(msg.id, 4, "jev_body", Some("typesafe/jev"), true, 200)
            .expect("body write")
    );
    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.importance, Some(4));
    assert_eq!(record.grade_source.as_deref(), Some("jev_body"));
    assert!(record.truncated);
    // 已是正文级：不再重复入选。
    assert!(store.list_jev_grade_candidates(50).expect("c").is_empty());
}

/// LLM 行是权威：Jev 不得覆盖，且该邮件不再进入 Jev 候选。
#[test]
fn jev_never_overwrites_llm_and_llm_stops_jev() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let msg = message(account.id, folder.id, "m", 1_000);
    store.insert_message_envelope(&msg).expect("inserts");
    store
        .set_message_body_ref(msg.id, "messages/m/body.emlpart")
        .expect("body ref");

    store
        .upsert_message_ai_summary(msg.id, "- 摘要", 5, Some("MiniMax-M3"), false, 100)
        .expect("llm write");
    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.grade_source.as_deref(), Some("llm"));
    assert!(!record.is_jev_sourced());

    let written = store
        .upsert_message_jev_grade(msg.id, 0, "jev_body", Some("typesafe/jev"), false, 200)
        .expect("jev write");
    assert!(!written, "LLM 已评分时 Jev 必须放弃");
    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.importance, Some(5), "重要度不得被 Jev 改写");
    assert_eq!(record.summary, "- 摘要", "总结不得被 Jev 清空");
    assert_eq!(record.grade_source.as_deref(), Some("llm"));
    assert!(
        store.list_jev_grade_candidates(50).expect("c").is_empty(),
        "LLM 已评分后不再触发 Jev"
    );
}

/// LLM 失败不得把已可见的 Jev 先验评分抹掉，且该行仍留在 LLM 总结候选里。
#[test]
fn llm_failure_keeps_jev_grade_visible_and_still_pending() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let msg = message(account.id, folder.id, "m", 1_000);
    store.insert_message_envelope(&msg).expect("inserts");
    store
        .set_message_body_ref(msg.id, "messages/m/body.emlpart")
        .expect("body ref");
    store
        .upsert_message_jev_grade(msg.id, 1, "jev_body", Some("typesafe/jev"), false, 100)
        .expect("jev write");

    store
        .record_message_ai_failure(msg.id, "LLM_HTTP_STATUS_FAILED", 200)
        .expect("failure");

    let record = store
        .message_ai_summary(msg.id)
        .expect("read")
        .expect("row");
    assert_eq!(record.status, "done", "Jev 评分必须仍在 UI 可见");
    assert_eq!(record.importance, Some(1));
    assert_eq!(record.attempts, 1, "LLM 重试预算仍被记录");
    assert_eq!(record.last_error.as_deref(), Some("LLM_HTTP_STATUS_FAILED"));

    // 冷却期之外仍是 LLM 总结候选（Jev 行等价于 failed 行的重试口径）。
    let candidates = store
        .list_ai_summary_candidates(1_000, 9_999, 9_999, 3, 50)
        .expect("candidates");
    assert!(candidates.contains(&msg.id), "Jev 行必须仍被 LLM 处理");
}

/// Jev 先验行（无文字总结）不参与清理候选；LLM 行照旧参与。
#[test]
fn cleanup_candidates_skip_jev_rows() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let jev = message(account.id, folder.id, "jev", 1_000);
    let llm = message(account.id, folder.id, "llm", 1_001);
    store.insert_message_envelope(&jev).expect("inserts");
    store.insert_message_envelope(&llm).expect("inserts");
    store
        .upsert_message_jev_grade(jev.id, 1, "jev_body", Some("typesafe/jev"), false, 100)
        .expect("jev write");
    store
        .upsert_message_ai_summary(llm.id, "- 摘要", 1, Some("MiniMax-M3"), false, 100)
        .expect("llm write");

    let candidates = store.list_ai_cleanup_candidates(1, 50).expect("cleanup");
    let ids: Vec<Uuid> = candidates.iter().map(|c| c.envelope.id).collect();
    assert_eq!(ids, vec![llm.id], "只有带总结的 LLM 行进入清理候选");
}

/// Exchange 的 `ews-item:` 是占位引用：不得当作「正文就位」而进入正文级二次评分。
#[test]
fn jev_body_stage_skips_exchange_placeholder_refs() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let exchange = message(account.id, folder.id, "ews", 1_000);
    let imap = message(account.id, folder.id, "imap", 1_001);
    store.insert_message_envelope(&exchange).expect("inserts");
    store.insert_message_envelope(&imap).expect("inserts");
    store
        .set_message_body_ref(exchange.id, "ews-item:synthetic-exchange-item")
        .expect("ews ref");
    store
        .set_message_body_ref(imap.id, "messages/x/body.emlpart")
        .expect("imap ref");
    for id in [exchange.id, imap.id] {
        store
            .upsert_message_jev_grade(id, 2, "jev_envelope", Some("typesafe/jev"), false, 100)
            .expect("envelope grade");
    }

    let candidates = store.list_jev_grade_candidates(50).expect("candidates");
    assert_eq!(candidates.len(), 1, "只有真实 blob 才能升级为正文级");
    assert_eq!(candidates[0].0, imap.id);
    assert_eq!(candidates[0].1, mailbox_storage::JevGradeStage::Body);

    // Exchange 邮件不会因占位引用被反复选中（否则每轮都白跑一次载入失败）。
    store
        .upsert_message_jev_grade(imap.id, 3, "jev_body", Some("typesafe/jev"), false, 200)
        .expect("body grade");
    assert!(store.list_jev_grade_candidates(50).expect("c").is_empty());
}

/// Jev 刚评分的行（从未被 LLM 尝试）必须立即可进入 LLM 总结候选，不受 1h 冷却约束。
#[test]
fn freshly_jev_graded_row_is_immediately_llm_eligible() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed(&store);
    let msg = message(account.id, folder.id, "m", 1_000);
    store.insert_message_envelope(&msg).expect("inserts");
    store
        .set_message_body_ref(msg.id, "messages/m/body.emlpart")
        .expect("body ref");
    store
        .upsert_message_jev_grade(msg.id, 2, "jev_body", Some("typesafe/jev"), false, 1_000)
        .expect("jev write");

    // 冷却窗口内（retry_before = 刚写入之后）也应当入选：它从未被 LLM 尝试。
    let now = 1_000_i64;
    let candidates = store
        .list_ai_summary_candidates(1_000, now, now, 3, 50)
        .expect("candidates");
    assert!(
        candidates.contains(&msg.id),
        "刚评先验分的邮件不该被冷却挡在 LLM 队列外"
    );

    // LLM 尝试失败后，冷却语义恢复：窗口内不再入选。
    store
        .record_message_ai_failure(msg.id, "LLM_HTTP_STATUS_FAILED", now)
        .expect("failure");
    let candidates = store
        .list_ai_summary_candidates(1_000, now, now, 3, 50)
        .expect("candidates");
    assert!(!candidates.contains(&msg.id), "失败后进入冷却期");
    let candidates = store
        .list_ai_summary_candidates(1_000, now + 3_601, now + 3_601, 3, 50)
        .expect("candidates");
    assert!(candidates.contains(&msg.id), "冷却过后重试");
}
