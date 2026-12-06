#![allow(clippy::wildcard_imports)]
use super::*;

/// detect → 字典 upsert → （Message scope）档案落库 → 渲染。
pub(super) async fn detect_persist_render(
    session: &mut DeidSession,
    db: &DbService,
    message_key: Option<String>,
    input_hash: Option<String>,
    text: &str,
) -> AppResult<String> {
    let timer = session.measure(Phase::Detect);
    let response = detect_resilient(session, text).await?;
    reject_degraded(
        response.npu_active,
        response.degraded,
        session.allow_degraded,
    )?;
    validate_entity_spans(text, &response.entities)?;
    timer.finish();
    let policy_version = response
        .policy_version
        .clone()
        .unwrap_or_else(|| session.policy_version.clone());
    let model_version = response
        .model_version
        .clone()
        .unwrap_or_else(|| session.model_version.clone());

    let inputs: Vec<SpanInput> = response
        .entities
        .iter()
        .map(|entity| SpanInput {
            start: entity.start,
            end: entity.end,
            kind: entity.kind.clone(),
            normalized: deid::normalize(&entity.kind, &entity.text),
            original: entity.text.clone(),
            split: entity.split,
        })
        .collect();
    let timer = session.measure(Phase::PersistAndRender);
    let rendered = persist_and_render(
        session,
        db,
        message_key,
        input_hash,
        text,
        inputs,
        DetectVersions {
            policy_version,
            model_version,
        },
    )
    .await?;
    timer.finish();
    Ok(rendered)
}

/// 实体字典 upsert +（Message scope）档案落库（同一写事务）→ 渲染占位符。
async fn persist_and_render(
    session: &mut DeidSession,
    db: &DbService,
    message_key: Option<String>,
    input_hash: Option<String>,
    text: &str,
    inputs: Vec<SpanInput>,
    versions: DetectVersions,
) -> AppResult<String> {
    let (records, inputs) = db
        .write(move |store| {
            let mut records = Vec::with_capacity(inputs.len());
            for input in &inputs {
                records.push(store.deid_entity_get_or_create(
                    &input.kind,
                    &input.normalized,
                    &input.original,
                )?);
            }
            if let (Some(message_id), Some(hash)) = (&message_key, &input_hash) {
                let mut spans = Vec::with_capacity(inputs.len());
                for (input, record) in inputs.iter().zip(&records) {
                    spans.push(mailbox_storage::DeidSpan {
                        start: input.start,
                        end: input.end,
                        entity_id: u32::try_from(record.id).map_err(|_| AppError::Internal {
                            code: "DEID_ENTITY_ID_OVERFLOW".to_owned(),
                            message: "deid entity id exceeds u32".to_owned(),
                            retryable: false,
                        })?,
                        split: input.split,
                    });
                }
                store.message_deid_put(
                    message_id,
                    hash,
                    &versions.policy_version,
                    &versions.model_version,
                    &spans,
                )?;
            }
            Ok((records, inputs))
        })
        .await?;

    let mut ordinals: HashMap<(String, String), u32> = HashMap::with_capacity(inputs.len());
    for (input, record) in inputs.iter().zip(&records) {
        ordinals.insert(
            (input.kind.clone(), input.normalized.clone()),
            record.ordinal,
        );
        session.originals.insert(
            (input.kind.clone(), record.ordinal),
            record.original.clone(),
        );
    }
    let spans: Vec<deid::DeidSpan> = inputs
        .iter()
        .map(|input| deid::DeidSpan {
            start: input.start as usize,
            end: input.end as usize,
            kind: input.kind.clone(),
            split: input.split,
        })
        .collect();
    let outcome = deid::apply_spans(text, &spans, |kind, normalized, _original| {
        ordinals
            .get(&(kind.to_owned(), normalized.to_owned()))
            .copied()
            .unwrap_or(0)
    });
    if outcome.dropped > 0 {
        return Err(AppError::deid_protocol_mismatch(format!(
            "deid detect returned {} overlapping/out-of-bounds spans",
            outcome.dropped
        )));
    }
    for (kind, ordinal) in outcome.used {
        session.allowed.insert((kind, ordinal));
    }
    Ok(outcome.redacted)
}

/// detect 带一次恢复重试：传输失败/401 时先修复（token 重读或托管重启）、
/// 重等就绪（≤`DEID_DETECT_RETRY_BUDGET`）后重试一次；其余错误直接上抛。
async fn detect_resilient(
    session: &mut DeidSession,
    text: &str,
) -> AppResult<deid::DeidDetectResponse> {
    let categories = session.categories.clone();
    let min_score = session.min_score;
    let client = session.client.clone().ok_or_else(session_inactive)?;
    match detect_chunked(&client, text, &categories, min_score).await {
        Err(error) if deid_recoverable(&error) => {
            eprintln!(
                "[deid] detect 首次失败（{}），尝试恢复后重试",
                deid_gate_error(&error)
            );
            recover_deid_session(session, &error);
            let client = session.client.clone().ok_or_else(session_inactive)?;
            match deid_health_wait_within(
                &client,
                &session.deid_cfg,
                DEID_DETECT_RETRY_BUDGET,
                DEID_WARMUP_POLL,
            )
            .await
            {
                DeidWaitOutcome::Ready(health) => {
                    session.policy_version = health.policy_version.clone().unwrap_or_default();
                    session.model_version = health.model_version.clone().unwrap_or_default();
                }
                DeidWaitOutcome::Timeout { last_error, .. } => return Err(last_error),
            }
            let client = session.client.clone().ok_or_else(session_inactive)?;
            detect_chunked(&client, text, &categories, min_score).await
        }
        result => result,
    }
}

pub(super) fn deid_recoverable(error: &AppError) -> bool {
    matches!(
        error,
        AppError::Network { code, .. } if code == "DEID_UNAVAILABLE"
    ) || matches!(error, AppError::Auth { code, .. } if code == "DEID_UNAUTHORIZED")
}

fn recover_deid_session(session: &mut DeidSession, error: &AppError) {
    if matches!(error, AppError::Auth { code, .. } if code == "DEID_UNAUTHORIZED") {
        if let Ok(new_token) = deid_token_read(&AppSecretStore)
            && let Ok(client) = DeidClient::from_config(&session.deid_cfg, new_token)
        {
            session.client = Some(client);
        }
        if terminate_managed_server() {
            eprintln!("[deid] 401 后重启托管服务以拾取新 token");
        }
    } else if let Err(failure) = ensure_deid_server(&session.deid_cfg) {
        eprintln!("[deid] detect 失败后的托管确保失败: {}", failure.message);
    }
}

fn session_inactive() -> AppError {
    AppError::Internal {
        code: "DEID_SESSION_INACTIVE".to_owned(),
        message: "deid session has no client".to_owned(),
        retryable: false,
    }
}

async fn detect_chunked(
    client: &DeidClient,
    text: &str,
    categories: &[String],
    min_score: Option<f32>,
) -> AppResult<deid::DeidDetectResponse> {
    if text.chars().count() <= DEID_DETECT_CHUNK_CHARS {
        return client.detect(text, categories, min_score).await;
    }
    let mut merged: Option<deid::DeidDetectResponse> = None;
    let mut offset = 0u32;
    for chunk in split_detect_chunks(text) {
        let mut response = client.detect(&chunk, categories, min_score).await?;
        let chunk_chars = u32::try_from(chunk.chars().count()).unwrap_or(u32::MAX);
        for entity in &mut response.entities {
            entity.start = entity.start.saturating_add(offset);
            entity.end = entity.end.saturating_add(offset);
        }
        offset = offset.saturating_add(chunk_chars);
        match &mut merged {
            None => merged = Some(response),
            Some(acc) => {
                acc.entities.extend(response.entities);
                acc.npu_active =
                    Some(acc.npu_active == Some(true) && response.npu_active == Some(true));
                acc.degraded = Some(acc.degraded == Some(true) || response.degraded == Some(true));
                acc.latency_ms =
                    Some(acc.latency_ms.unwrap_or(0.0) + response.latency_ms.unwrap_or(0.0));
                if acc.model_version.is_none() {
                    acc.model_version = response.model_version;
                }
                if acc.policy_version.is_none() {
                    acc.policy_version = response.policy_version;
                }
            }
        }
    }
    merged.ok_or_else(|| AppError::Internal {
        code: "DEID_EMPTY".to_owned(),
        message: "detect produced no chunks".to_owned(),
        retryable: false,
    })
}

pub(super) fn split_detect_chunks(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut rest = text;
    while rest.chars().count() > DEID_DETECT_CHUNK_CHARS {
        let hard = rest
            .char_indices()
            .nth(DEID_DETECT_CHUNK_CHARS)
            .map_or(rest.len(), |(byte, _)| byte);
        let floor = rest[..hard]
            .char_indices()
            .nth(DEID_DETECT_CHUNK_CHARS.saturating_sub(DEID_CHUNK_SOFT_WINDOW))
            .map_or(0, |(byte, _)| byte);
        let cut = rest[floor..hard]
            .char_indices()
            .rev()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(hard, |(byte, ch)| floor + byte + ch.len_utf8());
        chunks.push(rest[..cut].to_owned());
        rest = &rest[cut..];
    }
    if !rest.is_empty() {
        chunks.push(rest.to_owned());
    }
    chunks
}
