use super::*;

pub(crate) fn run_unsubscribe_scan(job_id: Uuid) -> Result<UnsubscribeScanResultDto, String> {
    ensure_unsubscribe_running(job_id)?;
    let cancellation = unsubscribe_cancellation(job_id)?;
    update_job_progress(job_id, "load", "加载账户与配置…", 0, 0);
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store =
        MailboxStore::open_app_database_read_only(&paths).map_err(|error| error.to_string())?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let excludes = normalize_exclude_keywords(&config.unsubscribe.exclude_keywords);

    let query = cancellation.with_sql(&store, |store| {
        let target_accounts: Vec<_> = store
            .list_accounts()
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|a| {
                matches!(
                    a.protocol,
                    ProtocolKind::ImapSmtp
                        | ProtocolKind::Pop3Smtp
                        | ProtocolKind::Jmap
                        | ProtocolKind::Exchange
                        | ProtocolKind::TempEmail
                )
            })
            .collect();
        let account_ids: Vec<_> = target_accounts.iter().map(|a| a.id).collect();
        let account_email: HashMap<Uuid, String> = target_accounts
            .into_iter()
            .map(|a| (a.id, a.email))
            .collect();

        update_job_progress(job_id, "load", "查询近 7 天邮件…", 0, 0);
        let since = now_epoch().saturating_sub(7 * 86_400);
        let envelopes = store
            .list_recent_envelopes_for_accounts(&account_ids, since, 800)
            .map_err(|error| error.to_string())?;
        cancellation.check()?;
        let domain_counts = store
            .count_messages_by_sender_domain(&account_ids, since)
            .map_err(|error| error.to_string())?;
        Ok((envelopes, domain_counts, account_email))
    });
    ensure_unsubscribe_running(job_id)?;
    let (envelopes, domain_counts, account_email) = query?;

    let total = u32::try_from(envelopes.len()).unwrap_or(u32::MAX);
    let mut scanned = 0u32;
    let mut keyword_hits = 0u32;
    let mut skip_count = 0u32;
    let mut missing_body = 0u32;
    let mut candidates: Vec<(mailbox_core::MessageEnvelope, String, Vec<String>)> = Vec::new();
    let mut header_urls = HashMap::new();

    for env in envelopes {
        ensure_unsubscribe_running(job_id)?;
        scanned = scanned.saturating_add(1);
        if scanned == 1 || scanned.is_multiple_of(10) || scanned == total {
            update_job_progress(
                job_id,
                "scan",
                format!("扫描正文 {scanned}/{total}…"),
                scanned,
                total,
            );
        }

        let mut text = format!("{}\n{}\n{}", env.subject, env.from.address, env.snippet);
        // 先用信封字段做排除，省掉读 blob
        if text_matches_exclude(&text, &excludes)
            || text_matches_exclude(&domain_of(&env.from.address), &excludes)
        {
            skip_count = skip_count.saturating_add(1);
            continue;
        }

        match store.message_body_ref(env.id) {
            Ok(Some(body_ref)) => match blobs.read_limited(&body_ref, 48_000) {
                Ok(bytes) => {
                    if let Some(url) = header_unsubscribe_url(&bytes) {
                        header_urls.insert(env.id, url);
                    }
                    let body = String::from_utf8_lossy(&bytes);
                    let slice = truncate_str(body.as_ref(), 48_000);
                    text.push('\n');
                    text.push_str(slice);
                }
                Err(_) => missing_body = missing_body.saturating_add(1),
            },
            Ok(None) | Err(_) => missing_body = missing_body.saturating_add(1),
        }

        // 正文读完再排除一次（排除词可能在 body）
        if text_matches_exclude(&text, &excludes) {
            skip_count = skip_count.saturating_add(1);
            continue;
        }

        if !text_has_keyword(&text) && !header_urls.contains_key(&env.id) {
            continue;
        }
        keyword_hits = keyword_hits.saturating_add(1);
        let urls = extract_unsub_urls(&text);
        candidates.push((env, text, urls));
    }

    update_job_progress(
        job_id,
        "extract",
        format!("规则提取链接：命中 {keyword_hits}，排除 {skip_count}…"),
        scanned,
        total.max(1),
    );

    let mut used_llm = false;
    let mut llm_map: HashMap<String, (String, String, f32)> = HashMap::new();

    let model_candidates: Vec<_> = candidates
        .iter()
        .filter(|(message, _, _)| !header_urls.contains_key(&message.id))
        .collect();
    if config.llm.enabled
        && !model_candidates.is_empty()
        && ensure_ai_privacy_enabled(&config).is_ok()
    {
        ensure_unsubscribe_running(job_id)?;
        let batches = model_candidates.chunks(12).count();
        update_job_progress(
            job_id,
            "llm",
            format!("AI 结构化分析（0/{batches} 批）…"),
            0,
            u32::try_from(batches).unwrap_or(1),
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        match runtime.block_on(llm_enrich_unsubscribe_with_progress(
            &config,
            &model_candidates,
            job_id,
            batches,
        )) {
            Ok(map) => {
                used_llm = true;
                llm_map = map;
            }
            Err(_) => {
                update_job_progress(job_id, "llm", "AI 分析失败，回退规则提取…", 0, 1);
            }
        }
    } else if !config.llm.enabled {
        update_job_progress(
            job_id,
            "extract",
            "AI 未开启，使用规则提取…",
            scanned,
            total.max(1),
        );
    }

    update_job_progress(job_id, "assemble", "汇总列表…", scanned, total.max(1));
    let mut items = Vec::new();
    for (env, _text, urls) in &candidates {
        let mid = env.id.to_string();
        let domain = domain_of(&env.from.address);
        let domain_count = *domain_counts.get(&domain).unwrap_or(&0);
        let account_email = account_email
            .get(&env.account_id)
            .cloned()
            .unwrap_or_default();

        let (url, source, confidence, named_service) = if let Some(url) = header_urls.get(&env.id) {
            (url, "list_header", 1.0, None)
        } else if let Some((name, url, confidence)) = llm_map.get(&mid) {
            (url, "llm", *confidence, Some(name))
        } else if let Some(url) = urls.first() {
            (url, "rule", 0.55, None)
        } else {
            continue;
        };
        if let Some(target_domain) = unsubscribe_target_domain(url) {
            let service_name = named_service
                .cloned()
                .or_else(|| env.from.display_name.clone())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| domain.clone());
            items.push(UnsubscribeItemDto {
                message_id: mid,
                account_id: env.account_id.to_string(),
                account_email,
                from_address: env.from.address.clone(),
                from_display_name: env.from.display_name.clone(),
                subject: env.subject.clone(),
                date_epoch: env.date_epoch,
                service_name,
                unsubscribe_url: url.clone(),
                domain,
                target_domain,
                domain_count_7d: domain_count,
                source: source.to_owned(),
                confidence,
            });
        }
    }

    items.sort_by(|a, b| {
        b.domain_count_7d.cmp(&a.domain_count_7d).then_with(|| {
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });

    Ok(UnsubscribeScanResultDto {
        items,
        scanned,
        keyword_hits,
        excluded: skip_count,
        missing_body,
        used_llm,
    })
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "LLM 置信度 DTO 使用 f32，输入 JSON 数值按接口范围截断转换"
)]
pub(crate) async fn llm_enrich_unsubscribe_with_progress(
    config: &AppConfig,
    candidates: &[&(mailbox_core::MessageEnvelope, String, Vec<String>)],
    job_id: Uuid,
    batches: usize,
) -> Result<HashMap<String, (String, String, f32)>, String> {
    let runtime_cfg = LlmClientConfig::from_app_config(config);
    let secrets = AppSecretStore;
    let api_key = secrets
        .get_secret(&llm_api_key_target())
        .map_err(|error| error.to_string())?;
    let tool = unsubscribe_submit_tool();
    // 退订候选 payload 按 Message scope 逐条过脱敏网关（URL 走 [[URL_n]] 保留 host 形态）；
    // enabled 时服务不可达在此即失败，不向 LLM 发明文（fail-closed）。
    let mut deid = crate::ai::deid_session_for_ai_task(config).await?;
    let mut out = HashMap::new();
    let mut batch_i = 0usize;
    for chunk in candidates.chunks(12) {
        ensure_unsubscribe_running(job_id)?;
        batch_i += 1;
        update_job_progress(
            job_id,
            "llm",
            format!("AI 结构化分析（{batch_i}/{batches} 批）…"),
            u32::try_from(batch_i).unwrap_or(0),
            u32::try_from(batches).unwrap_or(1),
        );
        let mut payload = String::from(
            "从下列邮件中提取可退订项。只输出有明确退订链接的条目。url 必须是 http(s) 或 mailto。\n\n",
        );
        for (env, text, urls) in chunk {
            let body_snip: String = text.chars().take(1200).collect();
            let segment = format!(
                "---\nmessage_id: {}\nfrom: {}\nsubject: {}\nrule_urls: {}\nbody:\n{}\n",
                env.id,
                env.from.address,
                env.subject,
                urls.join(" | "),
                body_snip
            );
            let segment = prepare_ai_text(
                &mut deid,
                DeidSubject::Message { message_id: env.id },
                &segment,
            )
            .await
            .map_err(|error| crate::ai::deid_gate_error(&error))?;
            payload.push_str(&segment);
        }
        let mut request = LlmChatRequest::chat(
            runtime_cfg.model.clone(),
            vec![
                LlmChatMessage::new(
                    LlmRole::System,
                    "你是邮件退订助手。用 tool 返回结构化退订列表。",
                ),
                LlmChatMessage::new(LlmRole::User, payload),
            ],
            2048,
            "0.1",
        );
        append_deid_hint(&mut request, &deid);
        ensure_unsubscribe_running(job_id)?;
        let json = llm_send(&deid, &runtime_cfg, api_key.as_deref(), &request, &tool)
            .await
            .map_err(|e| e.to_string())?;
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json)
            && let Some(arr) = value.get("items").and_then(|v| v.as_array())
        {
            for item in arr {
                let mid = item
                    .get("message_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let service = item
                    .get("service_name")
                    .and_then(|v| v.as_str())
                    .map_or_else(
                        || "未知服务".to_owned(),
                        |value| restore_ai_output(&deid, value),
                    );
                let url = item
                    .get("unsubscribe_url")
                    .and_then(|v| v.as_str())
                    .map(|value| restore_ai_output(&deid, value))
                    .unwrap_or_default();
                let conf = item
                    .get("confidence")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.7) as f32;
                if unsubscribe_target_domain(&url).is_some()
                    && let Ok(id) = Uuid::parse_str(&mid)
                    && chunk.iter().any(|(message, text, _)| {
                        message.id == id && extract_urls(text).contains(&url)
                    })
                {
                    out.insert(mid, (service, url, conf.clamp(0.0, 1.0)));
                }
            }
        }
    }
    Ok(out)
}
