use super::*;

/// 只持久化本批成功脱敏键的答案，返回落库阶段独立计数。
pub(super) async fn persist_answers(
    db: &mailbox_storage::DbService,
    model: &str,
    keys: &[String],
    batch: &[JevItem],
    redacted_state: &Value,
    answers: &Value,
    now: i64,
) -> JevRoundOutcome {
    let mut outcome = JevRoundOutcome::default();
    for (index, key) in keys.iter().enumerate() {
        // 不信任网关会省略额外答案：只有本批成功脱敏的 state 才能落库。
        if redacted_state.get(key).is_none() {
            continue;
        }
        let Some(item) = batch.get(index) else {
            continue;
        };
        let Some(answer) = answers.get(key) else {
            continue;
        };
        // 先取出标量，避免把 `batch` 的借用带进 `move` 闭包。
        let message_id = item.message_id;
        let grade_source = item.stage.grade_source();
        let truncated = item.truncated;
        let model = model.to_owned();
        let score = match mailbox_core::parse_jev_score(answer, jev_level_count()) {
            Ok(score) => score,
            Err(error) => {
                eprintln!("[jev] 答案解析失败 {message_id}：{error}");
                mark_failed(message_id, now);
                outcome.failed += 1;
                continue;
            }
        };
        let level = score.level;
        let written = db
            .write(move |store| {
                let updated = store.upsert_message_jev_grade(
                    message_id,
                    level,
                    grade_source,
                    Some(&model),
                    truncated,
                    now,
                )?;
                if updated {
                    let l1_bucket = if level >= 4 {
                        Some(mailbox_core::CategoryBucket::Priority)
                    } else if level <= 1 {
                        Some(mailbox_core::CategoryBucket::Newsletter)
                    } else {
                        None
                    };
                    if let Some(bucket) = l1_bucket {
                        let _ = store.merge_message_classification(
                            message_id,
                            bucket,
                            None,
                            None,
                            mailbox_core::CategorySource::L1Jev,
                            false,
                        );
                    }
                }
                Ok(updated)
            })
            .await;
        match written {
            Ok(true) => {
                clear_failed(message_id);
                outcome.written += 1;
            }
            // 守卫拒绝：LLM 已评分（并发窗口内的正常情况），不是错误。
            Ok(false) => outcome.skipped += 1,
            Err(error) => {
                eprintln!("[jev] 写入失败 {message_id}：{error}");
                mark_failed(message_id, now);
                outcome.failed += 1;
            }
        }
    }
    outcome
}
