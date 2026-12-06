use super::summary_dispatch::{
    check_summary_settings, dispatch_prepared_message_summary, finish_summary_preparation,
    summary_result,
};
use super::*;
use crate::ai::telemetry::{Phase, Pipeline};

pub(crate) async fn run_message_summary_job(job_id: Uuid, message_id: Uuid) {
    if !set_ai_job_running(job_id, current_deid_badge()) {
        // 记录被取消/消失：也要尝试派发队列，避免运行位空转。
        dispatch_pending_summary_jobs();
        return;
    }
    match summarize_and_persist(message_id, Pipeline::Manual).await {
        Ok(Some(dto)) => complete_ai_job(job_id, dto.summary, dto.truncated),
        Ok(None) => fail_ai_job(job_id, "AI_SUMMARY_PAUSED".to_owned()),
        Err(error) => fail_ai_job(job_id, error),
    }
    dispatch_pending_summary_jobs();
}

pub(crate) async fn run_thread_summary_job(job_id: Uuid, thread_id: Uuid) {
    if !set_ai_job_running(job_id, current_deid_badge()) {
        return;
    }
    match execute_thread_summary(thread_id).await {
        Ok((summary, truncated)) => complete_ai_job(job_id, summary, truncated),
        Err(error) => fail_ai_job(job_id, error),
    }
}

pub(crate) async fn run_draft_reply_job(job_id: Uuid, request: AiDraftReplyRequestDto) {
    if !set_ai_job_running(job_id, current_deid_badge()) {
        return;
    }
    match execute_draft_reply(request).await {
        Ok((draft, truncated)) => complete_ai_job(job_id, draft, truncated),
        Err(error) => fail_ai_job(job_id, error),
    }
}

/// 单封总结执行结果（未落库）。
pub(crate) struct MessageSummaryOutcome {
    pub(crate) summary: String,
    pub(crate) importance: Option<u8>,
    pub(crate) truncated: bool,
    pub(crate) model: String,
}

struct PreparedMessageSummary {
    deid: DeidSession,
    runtime: LlmClientConfig,
    api_key: Option<String>,
    request: LlmChatRequest,
    truncated: bool,
}

async fn prepare_message_summary(
    message_id: Uuid,
    paths: &AppPaths,
    config: &AppConfig,
    pipeline: Pipeline,
) -> Result<PreparedMessageSummary, String> {
    // 脱敏会话先于正文加载建立：enabled 时服务不可达/token 缺失在此即失败，
    // 不会走到 LLM 调用（fail-closed）。
    let mut deid = measured_deid_session(config, pipeline).await?;
    let input_timer = pipeline.measure(Phase::LoadInput);
    let (envelope, body) = load_ai_message_plain(message_id, paths).await?;
    let (input, truncated) = summary_input_from_body(&body, config.llm.summarize_max_input_chars)
        .map_err(|error| error.to_string())?;
    // 附件只给文件名让 LLM 知情（正文引用已剥离附件本体）。
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let attachment_names = db
        .read(move |store| {
            Ok(store
                .list_message_attachments(message_id)
                .unwrap_or_default()
                .into_iter()
                .map(|meta| meta.filename)
                .collect::<Vec<_>>())
        })
        .await
        .map_err(|error| error.to_string())?;
    input_timer.finish();
    let runtime = LlmClientConfig::from_app_config(config);
    let secrets = AppSecretStore;
    let api_key = secrets
        .get_secret(&llm_api_key_target())
        .map_err(|error| error.to_string())?;
    // 主题+发件人+正文同一坐标系整段过网关，Message scope 走 message_deid 档案。
    let user_text = message_summary_user_text(&envelope, &input, &attachment_names);
    let redacted = prepare_ai_text(&mut deid, DeidSubject::Message { message_id }, &user_text)
        .await
        .map_err(|error| deid_gate_error(&error))?;
    let mut request = build_message_summary_request_prepared(&redacted, &runtime.model, config);
    append_deid_hint(&mut request, &deid);
    Ok(PreparedMessageSummary {
        deid,
        runtime,
        api_key,
        request,
        truncated,
    })
}

async fn execute_message_summary(
    message_id: Uuid,
    paths: &AppPaths,
    config: &AppConfig,
    pipeline: Pipeline,
    epoch: Option<u64>,
) -> Result<Option<MessageSummaryOutcome>, String> {
    let prepared = prepare_message_summary(message_id, paths, config, pipeline).await;
    if summary_result(crate::check_model_dispatch(epoch), pipeline)?.is_none() {
        return Ok(None);
    }
    let Some(PreparedMessageSummary {
        deid,
        runtime,
        api_key,
        request,
        truncated,
    }) = finish_summary_preparation(paths, pipeline, prepared)?
    else {
        return Ok(None);
    };
    let Some(json) = dispatch_prepared_message_summary(
        &deid,
        &runtime,
        api_key.as_deref(),
        &request,
        paths,
        pipeline,
    )
    .await?
    else {
        return Ok(None);
    };
    let (summary, importance) = mailbox_core::parse_message_summary_json(&json);
    let summary = restore_ai_output(&deid, &summary);
    Ok(Some(MessageSummaryOutcome {
        summary,
        importance,
        truncated,
        model: runtime.model,
    }))
}

/// 手动触发与自动流水线共用的「总结 + 落库 + 事件」核心。
///
/// 成功写 `status='done'`（未提供 importance 时保留空值）并 emit `ai://message_summary`；
/// 失败写 `status='failed'` 记录后向上返回错误。发送前暂停返回 `None` 且不写失败记录。
pub(crate) async fn summarize_and_persist(
    message_id: Uuid,
    pipeline: Pipeline,
) -> Result<Option<MessageAiSummaryDto>, String> {
    let epoch = crate::model_lock_epoch();
    if summary_result(crate::check_model_dispatch(epoch), pipeline)?.is_none() {
        return Ok(None);
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let Some(config) = summary_result(check_summary_settings(&paths, pipeline), pipeline)? else {
        return Ok(None);
    };
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let now = now_epoch_secs();
    let result = execute_message_summary(message_id, &paths, &config, pipeline, epoch).await;
    persist_message_summary_result(db, message_id, &config, now, result).await
}

pub(super) async fn persist_message_summary_result(
    db: &mailbox_storage::DbService,
    message_id: Uuid,
    config: &AppConfig,
    now: i64,
    result: Result<Option<MessageSummaryOutcome>, String>,
) -> Result<Option<MessageAiSummaryDto>, String> {
    match result {
        Ok(Some(outcome)) => {
            let model = outcome.model.clone();
            db.write(move |store| {
                store.upsert_message_ai_summary_with_optional_importance(
                    message_id,
                    &outcome.summary,
                    outcome.importance,
                    Some(&model),
                    outcome.truncated,
                    now,
                )
            })
            .await
            .map_err(|error| error.to_string())?;
            let dto = message_summary_dto(db, message_id, config)
                .await?
                .ok_or_else(|| {
                    "AI_SUMMARY_NOT_FOUND: summary row missing after upsert".to_owned()
                })?;
            emit_ai_message_summary(&dto);
            Ok(Some(dto))
        }
        Ok(None) => Ok(None),
        Err(error) if error.starts_with("APP_LOCKED:") => Err(error),
        Err(error) => {
            let persist_error = error.clone();
            let _ = db
                .write(move |store| {
                    store.record_message_ai_failure(message_id, &persist_error, now)
                })
                .await;
            Err(error)
        }
    }
}

/// 重建 DTO；`in_scope` 按当前配置现算（Inbox + scope 日期 + `ImapSmtp` + active）。
///
/// 邮件存在但无记录时返回 `status="none"` 的 DTO（`in_scope` 供阅读器区分
/// 「等待自动总结」与「范围外可手动」）；邮件不存在返回 `Ok(None)`。
pub(crate) async fn message_summary_dto(
    db: &mailbox_storage::DbService,
    message_id: Uuid,
    config: &AppConfig,
) -> Result<Option<MessageAiSummaryDto>, String> {
    let scope_days = i64::from(config.ai_triage.scope_days);
    db.read(move |store| {
        let envelope = match store.message_envelope(message_id) {
            Ok(envelope) => envelope,
            Err(AppError::NotFound { .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        let cutoff = now_epoch_secs().saturating_sub(scope_days.saturating_mul(86_400));
        let in_scope = envelope.date_epoch.is_some_and(|epoch| epoch >= cutoff)
            && store
                .folder_by_id(envelope.folder_id)
                .is_ok_and(|folder| folder.special_use == Some(SpecialUse::Inbox))
            && store
                .account_by_id(envelope.account_id)
                .ok()
                .flatten()
                .is_some_and(|account| {
                    account.protocol == ProtocolKind::ImapSmtp
                        && account.status == mailbox_core::AccountStatus::Active
                });
        let record = store.message_ai_summary(message_id)?;
        Ok(Some(match record {
            Some(record) => {
                let importance = record.effective_importance();
                MessageAiSummaryDto {
                    message_id: message_id.to_string(),
                    status: record.status,
                    importance,
                    summary: record.summary,
                    raw_importance: record.importance,
                    reviewed: record.reviewed,
                    truncated: record.truncated,
                    model: record.model,
                    grade_source: record.grade_source,
                    updated_at_epoch: record.updated_at_epoch,
                    error: record.last_error,
                    in_scope,
                }
            }
            None => MessageAiSummaryDto {
                message_id: message_id.to_string(),
                status: "none".to_owned(),
                summary: String::new(),
                importance: None,
                raw_importance: None,
                reviewed: false,
                truncated: false,
                model: None,
                grade_source: None,
                updated_at_epoch: 0,
                error: None,
                in_scope,
            },
        }))
    })
    .await
    .map_err(|error| error.to_string())
}

/// 广播单封总结更新事件（supervisor 未初始化时静默跳过）。
pub(crate) fn emit_ai_message_summary(dto: &MessageAiSummaryDto) {
    if let Some(app) = crate::runtime::SUPERVISOR
        .get()
        .map(|service| service.app.clone())
    {
        app.emit(crate::platform::AppEvent::AiMessageSummary(dto.clone()));
    }
}

/// 广播流水线轮末状态（`ai://triage_status`）；supervisor 未初始化时静默跳过。
pub(crate) fn emit_triage_status(dto: &AiTriageStatusDto) {
    if let Some(app) = crate::runtime::SUPERVISOR
        .get()
        .map(|service| service.app.clone())
    {
        app.emit(crate::platform::AppEvent::AiTriageStatus(dto.clone()));
    }
}

pub(crate) async fn load_ai_message_plain(
    message_id: Uuid,
    paths: &AppPaths,
) -> Result<(mailbox_core::MessageEnvelope, String), String> {
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let (envelope, body_ref) = db
        .read(move |store| {
            Ok((
                store.message_envelope(message_id)?,
                store.message_body_ref(message_id)?,
            ))
        })
        .await
        .map_err(|error| error.to_string())?;
    let body_ref = body_ref
        .ok_or_else(|| "AI_SUMMARY_BODY_MISSING: message body is not downloaded".to_owned())?;
    let paths = paths.clone();
    let permit = acquire_body_work().await?;
    let body = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
        // 只读前 8MiB：超大单部件邮件（数据库周报类常达 20MB+）按截断 MIME
        // 容错解析取头部文本，不再整体拒绝；LLM 输入另有
        // summarize_max_input_chars 截断，附件本就剥离在正文引用之外。
        let bytes = blobs
            .read_limited(&body_ref, 8 * 1024 * 1024)
            .map_err(|error| error.to_string())?;
        Ok::<_, String>(crate::sync_commands::parse_plain_message(&bytes))
    })
    .await
    .map_err(|error| error.to_string())??;
    Ok((envelope, body))
}

pub(crate) async fn execute_thread_summary(thread_id: Uuid) -> Result<(String, bool), String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    ensure_ai_privacy_enabled(&config).map_err(|error| error.to_string())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let messages = db
        .read(move |store| store.list_thread_messages(thread_id, 500, 0))
        .await
        .map_err(|error| error.to_string())?;
    if messages.is_empty() {
        return Err("AI_THREAD_EMPTY: no messages found for thread".to_owned());
    }
    // 线程摘要按 Message scope 逐封脱敏（每封独立档案，可复用），拼接文本本身不落档案。
    let mut deid = measured_deid_session(&config, Pipeline::Manual).await?;
    let budget = config.llm.summarize_max_input_chars.saturating_mul(2);
    let mut aggregate = String::new();
    let mut skipped = 0;
    for (index, message) in messages.iter().enumerate() {
        let input_timer = Pipeline::Manual.measure(Phase::LoadInput);
        let Ok((_envelope, body)) = load_ai_message_plain(message.id, &paths).await else {
            skipped += 1;
            continue;
        };
        input_timer.finish();
        let part = format!(
            "邮件 {}:\n主题：{}\n发件人：{}\n正文：\n{}",
            index + 1,
            message.subject,
            message.from.address,
            body.trim()
        );
        let part = prepare_ai_text(
            &mut deid,
            DeidSubject::Message {
                message_id: message.id,
            },
            &part,
        )
        .await
        .map_err(|error| deid_gate_error(&error))?;
        if aggregate.len().saturating_add(part.len()) > budget {
            skipped += 1;
            continue;
        }
        if !aggregate.is_empty() {
            aggregate.push_str("\n\n---\n\n");
        }
        aggregate.push_str(&part);
    }
    if aggregate.is_empty() {
        return Err("AI_THREAD_NO_READABLE_BODY: no readable message bodies in thread".to_owned());
    }
    let (input, truncated) =
        summary_input_from_body(&aggregate, config.llm.summarize_max_input_chars)
            .map_err(|error| error.to_string())?;
    let runtime = LlmClientConfig::from_app_config(&config);
    let secrets = AppSecretStore;
    let api_key = secrets
        .get_secret(&llm_api_key_target())
        .map_err(|error| error.to_string())?;
    let mut request = build_thread_summary_request(&input, &runtime.model, &config, skipped);
    append_deid_hint(&mut request, &deid);
    let tool = mailbox_core::thread_summary_submit_tool();
    crate::require_app_unlocked()?;
    let json = llm_send(&deid, &runtime, api_key.as_deref(), &request, &tool)
        .await
        .map_err(|error| error.to_string())?;
    let mut summary =
        restore_ai_output(&deid, &mailbox_core::format_thread_summary_from_json(&json));
    if skipped > 0 {
        summary.push_str("\n\n提示：有 ");
        summary.push_str(&skipped.to_string());
        summary.push_str(" 封邮件因正文未下载或无法读取被跳过。");
    }
    Ok((summary, truncated))
}

pub(crate) async fn execute_draft_reply(
    request: AiDraftReplyRequestDto,
) -> Result<(String, bool), String> {
    validate_ai_draft_request(&request).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    ensure_ai_privacy_enabled(&config).map_err(|error| error.to_string())?;
    // 草稿两路输入分属不同脱敏 scope：原邮件上下文 → Message，用户要点 → Adhoc。
    let mut deid = measured_deid_session(&config, Pipeline::Manual).await?;
    let (context, context_truncated) = if let Some(message_id) = request.message_id.as_deref() {
        let input_timer = Pipeline::Manual.measure(Phase::LoadInput);
        let message_id = Uuid::parse_str(message_id).map_err(|error| error.to_string())?;
        let db = crate::database::service().map_err(|error| error.to_string())?;
        let has_body = db
            .read(move |store| store.message_body_ref(message_id))
            .await
            .map_err(|error| error.to_string())?
            .is_some();
        if has_body {
            let (envelope, body) = load_ai_message_plain(message_id, &paths).await?;
            let (input, truncated) =
                summary_input_from_body(&body, config.llm.summarize_max_input_chars)
                    .map_err(|error| error.to_string())?;
            let context = format!(
                "原邮件主题：{}\n原邮件发件人：{}\n原邮件正文：\n{}",
                envelope.subject, envelope.from.address, input
            );
            input_timer.finish();
            let context = prepare_ai_text(&mut deid, DeidSubject::Message { message_id }, &context)
                .await
                .map_err(|error| deid_gate_error(&error))?;
            (Some(context), truncated)
        } else {
            input_timer.finish();
            (None, false)
        }
    } else {
        (None, false)
    };
    let runtime = LlmClientConfig::from_app_config(&config);
    let secrets = AppSecretStore;
    let api_key = secrets
        .get_secret(&llm_api_key_target())
        .map_err(|error| error.to_string())?;
    let prompt = prepare_ai_text(&mut deid, DeidSubject::Adhoc, request.prompt.trim())
        .await
        .map_err(|error| deid_gate_error(&error))?;
    let tone = request.tone.as_deref().unwrap_or("专业、简洁");
    let mut request = build_draft_reply_request_prepared(
        tone,
        &prompt,
        context.as_deref(),
        &runtime.model,
        &config,
    );
    append_deid_hint(&mut request, &deid);
    let tool = mailbox_core::draft_reply_submit_tool();
    crate::require_app_unlocked()?;
    let json = llm_send(&deid, &runtime, api_key.as_deref(), &request, &tool)
        .await
        .map_err(|error| error.to_string())?;
    let draft = restore_ai_output(&deid, &mailbox_core::format_draft_reply_from_json(&json));
    Ok((draft, context_truncated))
}

pub(crate) fn ensure_ai_privacy_enabled(config: &AppConfig) -> mailbox_core::AppResult<()> {
    if !config.llm.enabled {
        Err(AppError::validation(
            "AI_PRIVACY_DISABLED",
            "AI privacy switch is disabled",
        ))
    } else if !config.llm.privacy_notice_acknowledged {
        Err(AppError::validation(
            "AI_PRIVACY_NOTICE_REQUIRED",
            "AI privacy notice acknowledgement is required",
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn validate_ai_draft_request(
    request: &AiDraftReplyRequestDto,
) -> mailbox_core::AppResult<()> {
    if request.prompt.trim().is_empty() {
        return Err(AppError::validation(
            "AI_DRAFT_PROMPT_EMPTY",
            "draft prompt is required",
        ));
    }
    Ok(())
}
