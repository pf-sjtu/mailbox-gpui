use super::retry::RetryContext;
use super::*;

const MAX_SUMMARY_BODY_BYTES: usize = 2 * 1024 * 1024;

pub(crate) fn set_ai_job_progress(job_id: Uuid, progress: impl Into<String>) {
    let Ok(mut jobs) = ai_jobs().lock() else {
        return;
    };
    if let Some(record) = jobs.get_mut(&job_id)
        && record.status != AiJobStatus::Cancelled
    {
        let progress = progress.into();
        if record.progress.as_deref() != Some(progress.as_str()) {
            record.progress = Some(progress);
            drop(jobs);
            emit_ai_job_changed(job_id);
        }
    }
}

pub(crate) fn is_ai_job_cancelled(job_id: Uuid) -> bool {
    let Ok(jobs) = ai_jobs().lock() else {
        return true;
    };
    jobs.get(&job_id)
        .is_none_or(|r| r.status == AiJobStatus::Cancelled)
}

pub(crate) fn find_active_inbox_summary_job() -> Option<Uuid> {
    let Ok(jobs) = ai_jobs().lock() else {
        return None;
    };
    jobs.values()
        .find(|r| {
            r.feature == INBOX_SUMMARY_FEATURE
                && matches!(r.status, AiJobStatus::Queued | AiJobStatus::Running)
        })
        .map(|r| r.job_id)
}

pub(crate) async fn run_inbox_summary_job(
    job_id: Uuid,
    week_start_epoch: i64,
    since_24h_epoch: i64,
    utc_offset_secs: i64,
) {
    if !set_ai_job_running(job_id, current_deid_badge()) {
        return;
    }
    let context = match RetryContext::start(job_id) {
        Ok(context) => context,
        Err(error) => {
            fail_ai_job(job_id, error);
            return;
        }
    };
    match execute_inbox_summary_scoped(context, week_start_epoch, since_24h_epoch, utc_offset_secs)
        .await
    {
        Ok(report) => {
            if let Err(error) = context.ensure_live() {
                fail_ai_job(job_id, error);
                return;
            }
            let truncated = report.meta.truncated_any;
            let json = match serde_json::to_string(&report) {
                Ok(v) => v,
                Err(error) => {
                    fail_ai_job(job_id, error.to_string());
                    return;
                }
            };
            if let Ok(paths) = AppPaths::default_paths() {
                if let Err(error) = validate_completed_summary(&paths, &report) {
                    fail_ai_job(job_id, error);
                    return;
                }
                if let Err(error) = context.ensure_live() {
                    fail_ai_job(job_id, error);
                    return;
                }
                let _ = save_inbox_summary_cache(&paths, &report);
            }
            complete_ai_job(job_id, json, truncated);
        }
        Err(error) => fail_ai_job(job_id, error),
    }
}

pub(crate) async fn execute_inbox_summary(
    job_id: Uuid,
    week_start_epoch: i64,
    since_24h_epoch: i64,
    utc_offset_secs: i64,
) -> Result<InboxSummaryReport, String> {
    execute_inbox_summary_scoped(
        RetryContext::start(job_id)?,
        week_start_epoch,
        since_24h_epoch,
        utc_offset_secs,
    )
    .await
}

async fn execute_inbox_summary_scoped(
    context: RetryContext,
    week_start_epoch: i64,
    since_24h_epoch: i64,
    utc_offset_secs: i64,
) -> Result<InboxSummaryReport, String> {
    let job_id = context.job_id;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    ensure_ai_privacy_enabled(&config).map_err(|error| error.to_string())?;

    set_ai_job_progress(job_id, "选取邮件…");
    context.ensure_live()?;

    let data_snapshot_epoch = now_epoch_secs().saturating_sub(1);
    let input_timer =
        crate::ai::telemetry::Pipeline::Inbox.measure(crate::ai::telemetry::Phase::LoadInput);
    let body_budget = acquire_body_work().await?;
    let (
        mut prepared,
        skipped_no_body,
        truncated_any,
        unread_in_scope,
        recent_24h_count,
        account_ids,
    ) = tokio::task::spawn_blocking(move || {
        let database = crate::database::service().map_err(|e| e.to_string())?;
        let (unread_in_scope, recent_24h_count, candidates, account_ids) = database
            .read_blocking(move |store| {
                let unread = store.count_inbox_unread_in_window(week_start_epoch)?;
                let recent = store.count_inbox_messages_since(since_24h_epoch)?;
                let candidates = store
                    .list_inbox_summary_candidates(
                        week_start_epoch,
                        since_24h_epoch,
                        INBOX_SUMMARY_SOFT_CAP,
                    )?
                    .into_iter()
                    .map(|envelope| {
                        let reference = store.message_body_ref(envelope.id)?;
                        Ok((envelope, reference))
                    })
                    .collect::<mailbox_core::AppResult<Vec<_>>>()?;
                Ok((unread, recent, candidates, summary_account_ids(store)?))
            })
            .map_err(|e| e.to_string())?;
        let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;

        let mut prepared = Vec::new();
        let mut skipped_no_body = 0u32;
        let mut truncated_any = false;
        let mut index = 0usize;

        for (envelope, reference) in candidates {
            context.ensure_live()?;
            let Some(body_ref) = reference else {
                skipped_no_body += 1;
                continue;
            };
            let Ok(bytes) = blobs.read_limited(&body_ref, MAX_SUMMARY_BODY_BYTES + 1) else {
                skipped_no_body += 1;
                continue;
            };
            if bytes.len() > MAX_SUMMARY_BODY_BYTES {
                skipped_no_body += 1;
                continue;
            }
            let legacy_html = crate::sync_commands::raw_starts_with_html(&bytes)
                .then(|| String::from_utf8_lossy(&bytes));
            let plain = legacy_html
                .as_deref()
                .filter(|raw| looks_like_html_markup(raw))
                .map_or_else(
                    || crate::sync_commands::parse_plain_message(&bytes),
                    strip_html_to_plain,
                );
            if plain.is_empty() {
                let snippet = envelope.snippet.trim().to_owned();
                if snippet.is_empty() {
                    skipped_no_body += 1;
                    continue;
                }
                index += 1;
                prepared.push(PreparedMessage {
                    r#ref: format!("m{index}"),
                    envelope,
                    plain: snippet,
                    utc_offset_secs,
                    block_redacted: None,
                });
                continue;
            }
            let (body, trunc) = truncate_chars(&plain, PER_MESSAGE_BODY_CHARS);
            truncated_any |= trunc;
            index += 1;
            prepared.push(PreparedMessage {
                r#ref: format!("m{index}"),
                envelope,
                plain: body,
                utc_offset_secs,
                block_redacted: None,
            });
        }

        Ok::<_, String>((
            prepared,
            skipped_no_body,
            truncated_any,
            unread_in_scope,
            recent_24h_count,
            account_ids,
        ))
    })
    .await
    .map_err(|_| "AI_BODY_WORKER_FAILED".to_owned())??;
    input_timer.finish();
    drop(body_budget);
    let now = now_epoch_secs();
    let mut cache_scope = InboxSummaryScope {
        account_ids,
        configuration_sha256: summary_configuration_hash(&config)?,
        read_since_epoch: since_24h_epoch,
        utc_offset_secs,
        data_snapshot_epoch,
        deid_policy_version: None,
    };
    if prepared.is_empty() {
        context.ensure_live()?;
        context.discard_pending()?;
        return Ok(InboxSummaryReport {
            title: "邮件 AI 摘要".to_owned(),
            overview: "当前窗口内没有可分析的本地正文（收件箱/垃圾邮件）。请先同步或打开邮件以下载正文缓存。"
                .to_owned(),
            items: Vec::new(),
            meta: InboxSummaryMeta {
                generated_at_epoch: now,
                window_start_epoch: week_start_epoch,
                read_lookback_secs: (now - since_24h_epoch).max(0),
                unread_in_scope,
                recent_24h_count,
                included: 0,
                skipped_no_body,
                batch_count: 0,
                truncated_any: false,
                message_index: Vec::new(),
                cache_scope: Some(cache_scope),
            },
            deid: current_deid_badge(),
        });
    }

    let message_index: Vec<InboxSummaryMessageRef> = prepared
        .iter()
        .map(|p| InboxSummaryMessageRef {
            r#ref: p.r#ref.clone(),
            message_id: p.envelope.id.to_string(),
            account_id: p.envelope.account_id.to_string(),
            folder_id: p.envelope.folder_id.to_string(),
            subject: p.envelope.subject.clone(),
            from_address: p.envelope.from.address.clone(),
            date_epoch: p.envelope.date_epoch,
            seen: p.envelope.seen,
        })
        .collect();
    let allowed_refs: HashSet<String> = message_index.iter().map(|m| m.r#ref.clone()).collect();

    // 脱敏：每条消息块按 Message scope 过网关（message_deid 档案按消息复用），
    // enabled 且服务/凭据不可用时在此失败，不会进入 LLM 批处理（fail-closed）。
    let mut deid = measured_deid_session(&config, crate::ai::telemetry::Pipeline::Inbox).await?;
    if deid.enabled() {
        set_ai_job_progress(job_id, "本地脱敏…");
        for msg in &mut prepared {
            context.ensure_current()?;
            let block = format_message_block(msg);
            msg.block_redacted = Some(
                prepare_ai_text(
                    &mut deid,
                    DeidSubject::Message {
                        message_id: msg.envelope.id,
                    },
                    &block,
                )
                .await
                .map_err(|error| deid_gate_error(&error))?,
            );
        }
    }
    if deid.enabled() && !deid.policy_version.is_empty() {
        cache_scope.deid_policy_version = Some(deid.policy_version.clone());
    }
    let deid = std::sync::Arc::new(deid);

    let max_chars = config.llm.summarize_max_input_chars.max(2_000);
    let batch_budget = max_chars.saturating_mul(85) / 100;
    let batches = pack_batches(&prepared, batch_budget.max(800));

    let runtime = LlmClientConfig::from_app_config(&config);
    let secrets = AppSecretStore;
    let api_key = secrets
        .get_secret(&llm_api_key_target())
        .map_err(|error| error.to_string())?;
    let tool = inbox_summary_submit_tool();

    let mut llm_payload = batches::summarize_batches(
        context,
        &runtime,
        api_key.as_deref(),
        &config,
        &cache_scope,
        &batches,
        &tool,
        &deid,
    )
    .await?;

    // restore 在 sanitize/落缓存前做：overview 与 items.title/detail 还原占位符
    // （merge 输入保持占位符形态，中间结果不提前还原）。
    llm_payload.overview = restore_ai_output(&deid, &llm_payload.overview);
    for item in &mut llm_payload.items {
        item.title = restore_ai_output(&deid, &item.title);
        item.detail = restore_ai_output(&deid, &item.detail);
    }

    let items = sanitize_items(llm_payload.items, &allowed_refs);
    let now = now_epoch_secs();
    Ok(InboxSummaryReport {
        title: "邮件 AI 摘要".to_owned(),
        overview: normalize_llm_prose_escapes(llm_payload.overview.trim()),
        items,
        meta: InboxSummaryMeta {
            generated_at_epoch: now,
            window_start_epoch: week_start_epoch,
            read_lookback_secs: (now - since_24h_epoch).max(0),
            unread_in_scope,
            recent_24h_count,
            included: u32::try_from(prepared.len()).unwrap_or(u32::MAX),
            skipped_no_body,
            batch_count: u32::try_from(batches.len()).unwrap_or(0),
            truncated_any,
            message_index,
            cache_scope: Some(cache_scope),
        },
        deid: Some(if deid.enabled() {
            "applied".to_owned()
        } else {
            "off".to_owned()
        }),
    })
}
