use super::*;

/// 选出本轮候选并载入判定文本：返回 `(条目, 跳过数)`；DB 读取失败返回 `Err(())`。
pub(super) async fn collect_items(
    config: &AppConfig,
    db: &mailbox_storage::DbService,
    paths: &AppPaths,
    now: i64,
) -> Result<(Vec<JevItem>, usize), ()> {
    let budget = config.jev.max_per_round.max(1);
    // 多取一倍：冷却中的条目会占位，避免它们把本轮预算全部吃掉。
    let fetch_limit = budget.saturating_mul(2);
    let cutoff = now.saturating_sub(90 * 86_400);
    let candidates = db
        .read(move |store| store.list_jev_grade_candidates_since(cutoff, fetch_limit))
        .await
        .map_err(|_| ())?;
    let limit = usize::try_from(budget).unwrap_or(usize::MAX);
    let mut selected = Vec::new();
    let mut skipped = 0_usize;
    for (message_id, stage) in candidates {
        if selected.len() >= limit {
            break;
        }
        if is_cooling(message_id, now) {
            skipped += 1;
            continue;
        }
        selected.push((message_id, stage));
    }
    let mut items = Vec::with_capacity(selected.len());
    for (message_id, stage) in selected {
        match load_item(
            db.clone(),
            paths.clone(),
            message_id,
            stage,
            config.jev.max_input_chars,
        )
        .await
        {
            Ok(item) => items.push(item),
            Err(error) => {
                eprintln!("[jev] 载入 {message_id} 失败：{error}");
                mark_failed(message_id, now);
                skipped += 1;
            }
        }
    }
    Ok((items, skipped))
}

/// 载入单条候选的判定文本。
pub(super) async fn load_item(
    db: mailbox_storage::DbService,
    paths: AppPaths,
    message_id: Uuid,
    stage: JevGradeStage,
    max_chars: usize,
) -> Result<JevItem, String> {
    let (envelope, attachment_names) = db
        .read(move |store| {
            Ok((
                store.message_envelope(message_id)?,
                store
                    .list_message_attachments(message_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|meta| meta.filename)
                    .collect::<Vec<_>>(),
            ))
        })
        .await
        .map_err(|error| error.to_string())?;
    let body = if stage.uses_body() {
        // 与 LLM 通道同源：同一份 blob → mail-parser 纯文本。
        let (_envelope, body) = crate::ai::load_ai_message_plain(message_id, &paths).await?;
        Some(body)
    } else {
        None
    };
    let full = jev_state_text(
        &envelope,
        Some(&envelope.snippet),
        body.as_deref(),
        &attachment_names,
    );
    let truncated = full.chars().count() > max_chars;
    let text = if truncated {
        full.chars().take(max_chars).collect()
    } else {
        full
    };
    Ok(JevItem {
        message_id,
        stage,
        text,
        truncated,
    })
}

/// 按阶段分组后，按条数与字符预算双约束分批。
pub(super) fn build_batches(items: Vec<JevItem>, batch_size: usize) -> Vec<Vec<JevItem>> {
    let (envelope_items, body_items): (Vec<_>, Vec<_>) = items
        .into_iter()
        .partition(|item| item.stage == JevGradeStage::Envelope);
    let mut batches = Vec::new();
    for group in [envelope_items, body_items] {
        let mut current: Vec<JevItem> = Vec::new();
        let mut chars = 0_usize;
        for item in group {
            let size = item.text.chars().count();
            if !current.is_empty()
                && (current.len() >= batch_size || chars + size > JEV_BATCH_CHAR_BUDGET)
            {
                batches.push(std::mem::take(&mut current));
                chars = 0;
            }
            chars += size;
            current.push(item);
        }
        if !current.is_empty() {
            batches.push(current);
        }
    }
    batches
}
