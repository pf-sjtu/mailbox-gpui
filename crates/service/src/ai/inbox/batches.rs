use super::retry::{RetryContext, batch_retry_key};
use super::*;
use std::future::Future;
use std::sync::Arc;

pub(crate) fn pack_batches(
    prepared: &[PreparedMessage],
    budget: usize,
) -> Vec<Vec<&PreparedMessage>> {
    let mut batches: Vec<Vec<&PreparedMessage>> = Vec::new();
    let mut current: Vec<&PreparedMessage> = Vec::new();
    let mut used = 0usize;
    for msg in prepared {
        let block = format_message_block(msg);
        let len = block.chars().count();
        if !current.is_empty() && used + len > budget {
            batches.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(msg);
        used += len + 2;
        if used >= budget {
            batches.push(std::mem::take(&mut current));
            used = 0;
        }
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// `deid` 为任务级脱敏会话（`Arc` 供并行 batch 共享）；`llm_send` 要求持有会话，
/// 使批处理无法绕过脱敏网关直发 LLM。
pub(super) async fn summarize_batches(
    context: RetryContext,
    runtime: &LlmClientConfig,
    api_key: Option<&str>,
    config: &AppConfig,
    scope: &InboxSummaryScope,
    batches: &[Vec<&PreparedMessage>],
    tool: &LlmToolDefinition,
    deid: &Arc<DeidSession>,
) -> Result<LlmSummaryPayload, String> {
    let total = batches.len();
    let requests: Vec<_> = batches
        .iter()
        .enumerate()
        .map(|(batch_idx, batch)| {
            let batch_no = batch_idx + 1;
            let user_body = batch
                .iter()
                .map(|m| format_message_block(m))
                .collect::<Vec<_>>()
                .join("\n\n");
            let mut request =
                build_batch_request(config, &runtime.model, batch_no, total, &user_body);
            append_deid_hint(&mut request, deid);
            request
        })
        .collect();
    context.ensure_live()?;
    let key = batch_retry_key(scope, config, batches, &requests, tool, deid, api_key)?;
    let mut outputs = context.take_outputs(key, total)?;
    let reused = outputs.iter().filter(|output| output.is_some()).count();
    set_ai_job_progress(context.job_id, format!("分析 batch {reused}/{total}"));
    let mut requests: Vec<_> = requests.into_iter().map(Some).collect();
    let result = summarize_batch_waves(
        &mut outputs,
        |count| {
            context.ensure_live()?;
            set_ai_job_progress(context.job_id, format!("分析 batch {count}/{total}"));
            Ok(())
        },
        |batch_idx| {
            let request = requests[batch_idx].take().expect("待分析批次只发送一次");
            let runtime = runtime.clone();
            let api_key = api_key.map(str::to_owned);
            let tool = tool.clone();
            let deid = Arc::clone(deid);
            async move {
                context.ensure_live()?;
                let json = llm_send(&deid, &runtime, api_key.as_deref(), &request, &tool)
                    .await
                    .map_err(|error| error.to_string())?;
                parse_llm_summary_payload(&json)
            }
        },
        |completed| async move {
            context.ensure_live()?;
            set_ai_job_progress(context.job_id, "合并结果…");
            merge_batch_summaries(runtime, api_key, config, &completed, tool, deid).await
        },
    )
    .await;
    context.ensure_live()?;
    if result.is_err() {
        context.save_failure(key, outputs);
    }
    result
}

pub(super) async fn summarize_batch_waves<'a, RunOne, Fetch, Merge, MergeResult>(
    outputs: &'a mut [Option<LlmSummaryPayload>],
    before_wave: impl FnMut(usize) -> Result<(), String>,
    run_one: RunOne,
    merge: Merge,
) -> Result<LlmSummaryPayload, String>
where
    RunOne: FnMut(usize) -> Fetch,
    Fetch: Future<Output = Result<LlmSummaryPayload, String>> + Send + 'static,
    Merge: FnOnce(Vec<&'a LlmSummaryPayload>) -> MergeResult,
    MergeResult: Future<Output = Result<LlmSummaryPayload, String>>,
{
    run_batch_waves(outputs, before_wave, run_one).await?;
    let completed = outputs
        .iter()
        .enumerate()
        .map(|(i, item)| item.as_ref().ok_or_else(|| format!("batch {i} missing")))
        .collect::<Result<Vec<_>, _>>()?;
    match completed.as_slice() {
        [only] => Ok((*only).clone()),
        _ => merge(completed).await,
    }
}

pub(super) async fn run_batch_waves<F, Request>(
    outputs: &mut [Option<LlmSummaryPayload>],
    mut before_wave: impl FnMut(usize) -> Result<(), String>,
    mut run_one: F,
) -> Result<(), String>
where
    F: FnMut(usize) -> Request,
    Request: Future<Output = Result<LlmSummaryPayload, String>> + Send + 'static,
{
    let missing: Vec<_> = (0..outputs.len())
        .filter(|&index| outputs[index].is_none())
        .collect();
    let mut completed = outputs.len() - missing.len();
    for wave in missing.chunks(BATCH_CONCURRENCY) {
        before_wave(completed + wave.len())?;
        let handles: Vec<_> = wave
            .iter()
            .copied()
            .map(|index| (index, crate::platform::spawn(run_one(index))))
            .collect();
        let mut first_error = None;
        for (index, handle) in handles {
            match handle
                .await
                .map_err(|error| format!("batch join failed: {error}"))
                .and_then(std::convert::identity)
            {
                Ok(payload) => {
                    outputs[index] = Some(payload);
                    completed += 1;
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
    }
    Ok(())
}

pub(crate) fn build_batch_request(
    config: &AppConfig,
    model: &str,
    batch_no: usize,
    batch_total: usize,
    user_body: &str,
) -> LlmChatRequest {
    LlmChatRequest::chat(
        model,
        vec![
            LlmChatMessage::new(
                LlmRole::System,
                "你是邮件收件箱助理。只提炼重点：行动项、截止日期、决策、风险与金额。\
用中文。禁止编造。refs 只能使用输入中出现的 mN（可写 m4,m5 或 m4-m13，勿写 UUID）。\
账号/编号请写在同一行（如 账户(8065)），不要拆成多行列表。\
overview 与 items.detail 可使用 Markdown（换行、**加粗**、- 或 1. 列表），禁止 HTML。\
通过 submit_inbox_summary 提交 overview 与 items。",
            ),
            LlmChatMessage::new(
                LlmRole::User,
                format!(
                    "这是第 {batch_no}/{batch_total} 批邮件（标签 mN）。请总结本批重点。\n\n{user_body}"
                ),
            ),
        ],
        config.llm.max_tokens.max(512),
        config.llm.temperature.clone(),
    )
}

/// 合并输入是各批已脱敏摘要（占位符形态），不再二次 detect
/// （避免 `[[EMAIL_n]]@domain` 被当成新实体二次包装破坏 restore）。
async fn merge_batch_summaries(
    runtime: &LlmClientConfig,
    api_key: Option<&str>,
    config: &AppConfig,
    batches: &[&LlmSummaryPayload],
    tool: &LlmToolDefinition,
    deid: &DeidSession,
) -> Result<LlmSummaryPayload, String> {
    let merged_input = batches
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let items = b
                .items
                .iter()
                .map(|it| {
                    format!(
                        "- {} | {} | refs={}",
                        it.title,
                        it.detail,
                        it.refs.join(",")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "### batch {}\noverview: {}\nitems:\n{}",
                i + 1,
                b.overview,
                items
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");

    let mut request = LlmChatRequest::chat(
        &runtime.model,
        vec![
            LlmChatMessage::new(
                LlmRole::System,
                "你是邮件收件箱助理。合并多批摘要：去重、按重要度排序、保留正确 refs（mN 或 m4-m13）。\
用中文。禁止编造。账号编号勿拆成列表。overview/detail 可使用 Markdown（换行、**加粗**、列表），禁止 HTML。\
通过 submit_inbox_summary 提交最终 overview 与 items。",
            ),
            LlmChatMessage::new(
                LlmRole::User,
                format!("请合并以下分批摘要：\n\n{merged_input}"),
            ),
        ],
        config.llm.max_tokens.max(768),
        config.llm.temperature.clone(),
    );
    append_deid_hint(&mut request, deid);
    crate::require_app_unlocked()?;
    let json = llm_send(deid, runtime, api_key, &request, tool)
        .await
        .map_err(|error| error.to_string())?;
    parse_llm_summary_payload(&json)
}

pub(crate) fn parse_llm_summary_payload(json: &str) -> Result<LlmSummaryPayload, String> {
    serde_json::from_str(json).map_err(|error| format!("LLM summary JSON invalid: {error}"))
}

pub(crate) fn sanitize_items(
    items: Vec<LlmSummaryItem>,
    allowed: &HashSet<String>,
) -> Vec<InboxSummaryItem> {
    items
        .into_iter()
        .filter_map(|item| {
            let title = normalize_llm_prose_escapes(item.title.trim());
            if title.is_empty() {
                return None;
            }
            let mut seen = HashSet::new();
            let refs: Vec<String> = item
                .refs
                .into_iter()
                .map(|r| r.trim().to_owned())
                .filter(|r| allowed.contains(r) && seen.insert(r.clone()))
                .collect();
            Some(InboxSummaryItem {
                title,
                detail: normalize_llm_prose_escapes(item.detail.trim()),
                refs,
            })
        })
        .collect()
}

/// LLM 偶发在 string 字段内写入字面量 `\n`/`\t`（非 JSON 转义后的真实控制符）。
/// 入库前还原，避免前端整段粘行并露出 `\n`。
pub(crate) fn normalize_llm_prose_escapes(value: &str) -> String {
    if !value.contains('\\') {
        return value.to_owned();
    }
    value
        .replace("\\r\\n", "\n")
        .replace("\\n", "\n")
        .replace("\\r", "\n")
        .replace("\\t", "\t")
}
