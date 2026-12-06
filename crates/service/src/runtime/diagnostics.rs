use super::*;
use crate::sync_commands::ImapReconciliationOutcome;

/// `--diagnostic-deid --message=<uuid> [--thread=<uuid>]`：
/// 对一封真实邮件依次跑 单封总结/会话总结/AI 草稿/收件箱摘要/退订扫描 五条
/// AI 外发路径，每条打印一行 JSON（含 result 供本地断言还原）。
/// 供 `scripts/check_deid_outbound.py` 验收用；不启动 GUI。
pub(crate) fn diagnostic_deid() -> Result<(), String> {
    let message_id = std::env::args()
        .find_map(|arg| arg.strip_prefix("--message=").map(str::to_owned))
        .and_then(|s| Uuid::parse_str(&s).ok())
        .ok_or_else(|| "--diagnostic-deid 需要 --message=<uuid>".to_owned())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(diagnostic_deid_async(message_id))?;
    // 退订扫描内部自建 current_thread runtime，不能嵌在 async 里跑。
    diagnostic_deid_unsubscribe();
    Ok(())
}

async fn diagnostic_deid_async(message_id: Uuid) -> Result<(), String> {
    let database = crate::database::service().map_err(|e| e.to_string())?;
    let emit = |path: &str, result: Result<String, String>| {
        let line = match result {
            Ok(result) => serde_json::json!({"path": path, "status": "ok", "result": result}),
            Err(error) => serde_json::json!({"path": path, "status": "failed", "error": error}),
        };
        println!("{line}");
    };

    // 0) deid 健康探测
    let config = AppConfig::load_default().map_err(|e| e.to_string())?;
    let health = async {
        let token = crate::ai::deid_token_read(&AppSecretStore)?;
        let client = mailbox_core::deid::DeidClient::from_config(&config.deid, token)?;
        client.health().await
    }
    .await;
    match health {
        Ok(h) => println!(
            "{}",
            serde_json::json!({"path":"health","status":"ok","npu_active":h.npu_active,
                "degraded":h.degraded,"model_version":h.model_version,
                "policy_version":h.policy_version,"protocol_version":h.protocol_version})
        ),
        Err(error) => println!(
            "{}",
            serde_json::json!({"path":"health","status":"failed","error":error.to_string()})
        ),
    }

    // 1) 单封总结（走完整 persist 路径）
    let summary =
        crate::ai::summarize_and_persist(message_id, crate::ai::telemetry::Pipeline::Manual)
            .await
            .and_then(|dto| {
                dto.map(|dto| dto.summary)
                    .ok_or_else(|| "AI_SUMMARY_PAUSED".to_owned())
            });
    emit("message_summary", summary);

    // 2) 会话总结
    let thread_arg = std::env::args()
        .find_map(|arg| arg.strip_prefix("--thread=").map(str::to_owned))
        .and_then(|s| Uuid::parse_str(&s).ok());
    let thread_id = match thread_arg {
        Some(thread_id) => Ok(thread_id),
        // 缺省按入库口径（compute_thread_id）从信封推导该邮件的 thread_id
        None => database
            .read(move |s| {
                s.message_envelope(message_id).map(|e| {
                    mailbox_core::compute_thread_id(e.account_id, &e.subject, &e.from.address)
                })
            })
            .await
            .map_err(|e| e.to_string()),
    };
    match thread_id {
        Ok(thread_id) => {
            let result = crate::ai::execute_thread_summary(thread_id)
                .await
                .map(|(summary, _)| summary);
            emit("thread_summary", result);
        }
        Err(error) => emit("thread_summary", Err(error.clone())),
    }

    // 3) AI 草稿（prompt 走 Adhoc scope）
    let draft = crate::ai::execute_draft_reply(AiDraftReplyRequestDto {
        message_id: Some(message_id.to_string()),
        prompt: "请确认收到并简要回复要点".to_owned(),
        tone: None,
    })
    .await
    .map(|(draft, _)| draft);
    emit("draft_reply", draft);

    // 4) 收件箱摘要（注册 job 使进度/取消查询有记录）
    let job_id = Uuid::new_v4();
    let _ = crate::ai::register_ai_job(AiJobRecord {
        job_id,
        status: AiJobStatus::Queued,
        feature: crate::ai::INBOX_SUMMARY_FEATURE.to_owned(),
        message_id: None,
        thread_id: None,
        result: None,
        error: None,
        truncated: false,
        progress: None,
        deid: None,
    });
    let now = now_epoch_secs();
    let inbox = crate::ai::execute_inbox_summary(job_id, now - 7 * 86_400, now - 86_400, 0)
        .await
        .map(|report| {
            serde_json::json!({"overview": report.overview, "items": report.items.len(),
                "deid": report.deid})
            .to_string()
        });
    emit("inbox_summary", inbox);
    Ok(())
}

fn diagnostic_deid_unsubscribe() {
    let job_id = Uuid::new_v4();
    let _ = crate::ai::register_ai_job(AiJobRecord {
        job_id,
        status: AiJobStatus::Queued,
        feature: "unsubscribe_scan".to_owned(),
        message_id: None,
        thread_id: None,
        result: None,
        error: None,
        truncated: false,
        progress: None,
        deid: None,
    });
    let line = match crate::unsubscribe::run_unsubscribe_scan(job_id) {
        Ok(dto) => serde_json::json!({"path":"unsubscribe_scan","status":"ok",
            "items": dto.items.len(), "used_llm": dto.used_llm}),
        Err(error) => {
            serde_json::json!({"path":"unsubscribe_scan","status":"failed","error":error})
        }
    };
    println!("{line}");
}

/// 真实配置收信诊断复用各协议的同步路径。支持指定目录的协议默认选 Inbox，
/// 其余协议按账户收信。不启动 outbox、维护、AI 或系统通知。
pub(crate) fn diagnostic_sync() -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let database = crate::database::service().map_err(|e| e.to_string())?;
        let accounts = database
            .read(mailbox_storage::MailboxStore::list_accounts)
            .await
            .map_err(|e| e.to_string())?;
        let mut results = Vec::new();
        for account in accounts {
            if let Some(filter) = std::env::args().find_map(|arg| arg.strip_prefix("--account=").map(str::to_owned))
                && account.id.to_string() != filter { continue; }
            let account_id = account.id;
            let folders = database.read(move |s| {
                if account.protocol == ProtocolKind::TempEmail {
                    s.list_folders(account_id)
                } else {
                    s.list_remote_folders(account_id)
                }
            }).await.map_err(|e| e.to_string())?;
            let inbox = std::env::args().find_map(|arg| arg.strip_prefix("--folder=").and_then(|f| f.parse::<Uuid>().ok())).or_else(|| folders.iter().find(|f| f.special_use == Some(SpecialUse::Inbox)).map(|f| f.id));
            let started = Instant::now();
            // 与运行期同一预算语义（单夹诊断 = 一夹预算 + 登录/发现兼底），
            // 不能用固定 65s，否则慢账户会被误报 SYNC_DEADLINE_EXCEEDED。
            let budget = crate::runtime::sync_budget_for(1) + SYNC_BUDGET_BASE;
            let outcome = tokio::time::timeout(budget, crate::sync_commands::sync_account_inner(None, account_id, Some(30), false, inbox, None, false)).await;
            let (status, inserted, code, reconciliation) = match outcome {
                Ok(Ok(report)) if report.folders.is_empty() => (
                    "failed", 0, Some("DIAGNOSTIC_NO_FOLDER_RESULTS".to_owned()), None
                ),
                Ok(Ok(report)) => {
                    if report.folders.iter().any(|f| f.error.is_none()) {
                        let _ = database.write(move |s| s.update_account_status(account_id, mailbox_core::AccountStatus::Active)).await;
                    }
                    (report_status(&report), report.total_inserted, report.folders.iter().find_map(|f| f.error.as_deref()).map(stable_error_code), imap_reconciliation_counts(&report))
                }
                Ok(Err(error)) => ("failed", 0, Some(stable_error_code(&error)), None),
                Err(_) => ("failed", 0, Some("SYNC_DEADLINE_EXCEEDED".into()), None),
            };
            let mut result = serde_json::json!({"accountId":account_id,"protocol":format!("{:?}",account.protocol),"status":status,"inserted":inserted,"errorCode":code,"elapsedMs":started.elapsed().as_millis()});
            if let Some(counts) = reconciliation {
                result["imapReconciliation"] = serde_json::to_value(counts).map_err(|error| error.to_string())?;
            }
            println!("{result}");
            results.push(result);
        }
        let report = serde_json::json!({"asOfEpochSecs":now(),"remoteWrites":false,"oauthRefreshDisabled":diagnostic_uses_existing_oauth(),"results":results});
        let paths = AppPaths::default_paths().map_err(|e| e.to_string())?;
        if let Some(receipt) = std::env::args_os().find_map(|arg| {
            arg.to_str().and_then(|text| text.strip_prefix("--diagnostic-receipt=")).map(std::path::PathBuf::from)
        }) {
            let output = std::fs::OpenOptions::new().write(true).create_new(true).open(receipt)
                .map_err(|error| error.to_string())?;
            serde_json::to_writer(output, &report).map_err(|error| error.to_string())?;
        } else {
            std::fs::write(paths.config_dir().join("diagnostic-sync.json"), serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImapReconciliationCounts {
    qresync: usize,
    verified_full: usize,
    legacy: usize,
    skipped: usize,
    failed: usize,
}

fn imap_reconciliation_counts(report: &AccountSyncReportDto) -> Option<ImapReconciliationCounts> {
    let mut modes = report
        .folders
        .iter()
        .filter_map(|folder| folder.imap_reconciliation)
        .peekable();
    modes.peek()?;
    let mut counts = ImapReconciliationCounts::default();
    for mode in modes {
        match mode {
            ImapReconciliationOutcome::Qresync => counts.qresync += 1,
            ImapReconciliationOutcome::VerifiedFull => counts.verified_full += 1,
            ImapReconciliationOutcome::Legacy => counts.legacy += 1,
            ImapReconciliationOutcome::Skipped => counts.skipped += 1,
            ImapReconciliationOutcome::Failed => counts.failed += 1,
        }
    }
    Some(counts)
}

#[cfg(test)]
#[test]
fn sync_diagnostic_counts_only_reported_imap_outcomes() {
    use crate::sync_commands::FolderSyncReportDto;
    use ImapReconciliationOutcome::{Failed, Legacy, Qresync, Skipped, VerifiedFull};

    let folder = |mode| FolderSyncReportDto {
        folder_id: "folder-private".into(),
        name: "name-private".into(),
        inserted: 0,
        skipped_existing: 0,
        uidvalidity_reset: false,
        error: Some("provider-detail-private".into()),
        imap_reconciliation: mode,
    };
    let mut report = AccountSyncReportDto {
        account_id: "account-private".into(),
        folders_synced: 0,
        total_inserted: 0,
        folders: vec![folder(None)],
    };
    assert!(imap_reconciliation_counts(&report).is_none());
    report.folders.extend(
        [Qresync, Qresync, VerifiedFull, Legacy, Skipped, Failed]
            .into_iter()
            .map(|mode| folder(Some(mode))),
    );
    let counts = imap_reconciliation_counts(&report).unwrap();
    assert_eq!(
        serde_json::to_value(counts).unwrap(),
        serde_json::json!({"qresync":2,"verifiedFull":1,"legacy":1,"skipped":1,"failed":1})
    );
}

pub(crate) fn diagnostic_stage(account: Uuid, stage: &str) {
    if std::env::args().any(|arg| arg == "--diagnostic-sync") {
        println!(
            "{}",
            serde_json::json!({"accountId":account,"stage":stage,"at":now()})
        );
    }
}

pub(crate) fn diagnostic_uses_existing_oauth() -> bool {
    std::env::args_os().any(|arg| arg == "--diagnostic-existing-oauth-only")
        && (is_observation_mode() || std::env::args_os().any(|arg| arg == "--diagnostic-sync"))
}

pub(crate) fn stable_error_code(error: &str) -> String {
    error
        .split(|c: char| !c.is_ascii_uppercase() && c != '_' && !c.is_ascii_digit())
        .find(|word| word.len() > 5 && word.contains('_'))
        .unwrap_or("SYNC_OPERATION_FAILED")
        .to_owned()
}

pub(crate) fn runtime_error(code: &str) -> AppError {
    AppError::Internal {
        code: code.into(),
        message: "后台任务服务暂不可用，请重试".into(),
        retryable: true,
    }
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

pub(crate) fn record_diagnostic(snapshot: &RunSnapshot) {
    // 只保留标识、阶段和稳定错误，不写服务端返回、邮箱地址或正文。
    if let Ok(paths) = AppPaths::default_paths() {
        let file = paths.config_dir().join("runtime-diagnostics.jsonl");
        if std::fs::metadata(&file).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
            let _ = std::fs::rename(
                &file,
                paths
                    .config_dir()
                    .join("runtime-diagnostics.previous.jsonl"),
            );
        }
        if let Ok(mut output) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(file)
        {
            let record = serde_json::json!({
                "runId": snapshot.run_id,
                "scope": snapshot.scope,
                "inboxStatus": snapshot.inbox_status,
                "status": snapshot.status,
                "phase": snapshot.phase,
                "errorCode": snapshot.error_code,
                "inserted": snapshot.inserted,
                "queuedAtEpochSecs": snapshot.queued_at_epoch_secs,
                "startedAtEpochSecs": snapshot.started_at_epoch_secs,
                "finishedAtEpochSecs": snapshot.finished_at_epoch_secs,
            });
            let _ = writeln!(output, "{record}");
        }
    }
}
