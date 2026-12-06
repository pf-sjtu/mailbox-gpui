//! Jev 先验评分的一轮执行：候选 → 取文本（信封级/正文级）→ 脱敏 → 判定 → 写库。

use super::*;
mod items;
mod persist;
use items::*;
use mailbox_storage::JevGradeStage;
use persist::persist_answers;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// 失败冷却（内存态）：判定失败不写库，靠它避免每个轮次重试同一批邮件。
const JEV_FAILURE_COOLDOWN_SECS: i64 = 1_800;

/// 单批总字符预算：判定模型输入有上限，超过会被网关拒（`max_tokens_exceeded`）。
const JEV_BATCH_CHAR_BUDGET: usize = 40_000;

static JEV_COOLDOWN: OnceLock<Mutex<HashMap<Uuid, i64>>> = OnceLock::new();

/// 网关限流（实测 opencode 免费通道返回 429 `FreeUsageLimitError`）后的全局暂停截止时刻。
///
/// 限流是**通道级**而非单封问题：给单封记冷却会把整批邮件白罚 30 分钟，
/// 因此改为全局暂停 + 指数退避，暂停期内整轮直接跳过。
static JEV_RATE_LIMIT_UNTIL: AtomicI64 = AtomicI64::new(0);
/// 当前退避时长（秒），成功后复位。
static JEV_RATE_LIMIT_BACKOFF_SECS: AtomicI64 = AtomicI64::new(60);
/// 并发成功/429 的状态转移须原子，不能让较早请求的成功抹掉新的暂停。
static JEV_RATE_LIMIT_GATE: Mutex<()> = Mutex::new(());

/// 限流退避上限（30min）；上限内指数增长。
const JEV_RATE_LIMIT_MAX_SECS: i64 = 1_800;

/// 距解除限流暂停还剩多少秒（0 = 未暂停）。
pub(crate) fn jev_rate_limited_seconds(now: i64) -> i64 {
    JEV_RATE_LIMIT_UNTIL
        .load(Ordering::Acquire)
        .saturating_sub(now)
        .max(0)
}

/// 记录一次限流：暂停当前退避时长，并把下次退避翻倍（封顶）。
fn note_rate_limit(now: i64) {
    let _gate = JEV_RATE_LIMIT_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // 同一限流窗口内的并发批次不应各自翻倍退避：只在「原本未暂停」时推进一次。
    if JEV_RATE_LIMIT_UNTIL.load(Ordering::Acquire) > now {
        return;
    }
    let backoff = JEV_RATE_LIMIT_BACKOFF_SECS
        .load(Ordering::Acquire)
        .clamp(60, JEV_RATE_LIMIT_MAX_SECS);
    JEV_RATE_LIMIT_UNTIL.store(now.saturating_add(backoff), Ordering::Release);
    JEV_RATE_LIMIT_BACKOFF_SECS.store(
        backoff.saturating_mul(2).min(JEV_RATE_LIMIT_MAX_SECS),
        Ordering::Release,
    );
    eprintln!("[jev] 网关限流，暂停 {backoff}s 后再试");
}

/// 一次成功请求即复位退避——限流窗口过去后应立刻恢复满速。
fn clear_rate_limit() {
    JEV_RATE_LIMIT_UNTIL.store(0, Ordering::Release);
    JEV_RATE_LIMIT_BACKOFF_SECS.store(60, Ordering::Release);
}

fn clear_rate_limit_after_success() {
    let _gate = JEV_RATE_LIMIT_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if jev_rate_limited_seconds(now_epoch_secs()) == 0 {
        clear_rate_limit();
    }
}

/// 判定该错误是否属于网关限流。
fn is_rate_limited(error: &mailbox_core::AppError) -> bool {
    let text = error.to_string();
    text.contains("429") || text.contains("Too Many Requests") || text.contains("Rate limit")
}

fn cooldown() -> &'static Mutex<HashMap<Uuid, i64>> {
    JEV_COOLDOWN.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_cooling(message_id: Uuid, now: i64) -> bool {
    cooldown()
        .lock()
        .is_ok_and(|map| map.get(&message_id).is_some_and(|until| *until > now))
}

fn mark_failed(message_id: Uuid, now: i64) {
    if let Ok(mut map) = cooldown().lock() {
        map.insert(message_id, now.saturating_add(JEV_FAILURE_COOLDOWN_SECS));
    }
}

fn clear_failed(message_id: Uuid) {
    if let Ok(mut map) = cooldown().lock() {
        map.remove(&message_id);
    }
}

/// 待判定条目：已按上限截断的 `state` 文本。
struct JevItem {
    message_id: Uuid,
    stage: JevGradeStage,
    text: String,
    truncated: bool,
}

/// 一轮 Jev 评分结果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct JevRoundOutcome {
    /// 真正写入的条数（LLM 已评分的会被守卫拒绝，不计入）。
    pub(crate) written: usize,
    /// 因冷却/加载失败被跳过的条数。
    pub(crate) skipped: usize,
    /// 判定失败的条数。
    pub(crate) failed: usize,
}

/// 执行一轮 Jev 先验评分（由 worker 调用）。
pub(crate) async fn run_jev_round(config: &AppConfig) -> JevRoundOutcome {
    let mut outcome = JevRoundOutcome::default();
    if !config.jev.enabled {
        return outcome;
    }
    if config.deid.enabled && crate::ai::deid_breaker_open(&config.deid.base_url) {
        eprintln!("[jev] deid 断路器冷却中，跳过本轮");
        return outcome;
    }
    let Ok(client) = config.jev.client_config() else {
        eprintln!("[jev] 客户端配置无效，跳过本轮");
        return outcome;
    };
    let Ok(paths) = AppPaths::default_paths() else {
        return outcome;
    };
    let Ok(db) = crate::database::service() else {
        return outcome;
    };
    let now = now_epoch_secs();
    if jev_rate_limited_seconds(now_epoch_secs()) > 0 {
        return outcome;
    }
    let Ok((items, skipped)) = collect_items(config, db, &paths, now).await else {
        return outcome;
    };
    outcome.skipped += skipped;
    if items.is_empty() {
        return outcome;
    }
    let api_key = AppSecretStore
        .get_secret(&jev_api_key_target())
        .ok()
        .flatten();
    let Ok(session) = crate::ai::deid_session_for_ai_task(config).await else {
        eprintln!("[jev] 脱敏会话建立失败，跳过本轮");
        return outcome;
    };
    let session = Arc::new(tokio::sync::Mutex::new(session));
    let semaphore = Arc::new(tokio::sync::Semaphore::new(
        config.jev.effective_concurrency(),
    ));
    let batches = build_batches(items, config.jev.effective_batch_size());
    let mut tasks = Vec::with_capacity(batches.len());
    for batch in batches {
        // 限流是通道级的：一旦暂停，本轮不再投递剩余批次（否则会白白打满配额）。
        if jev_rate_limited_seconds(now_epoch_secs()) > 0 {
            outcome.skipped += batch.len();
            continue;
        }
        let session = Arc::clone(&session);
        let semaphore = Arc::clone(&semaphore);
        let client = client.clone();
        let api_key = api_key.clone();
        let db = db.clone();
        tasks.push(tokio::spawn(async move {
            let Ok(_permit) = semaphore.acquire_owned().await else {
                return JevRoundOutcome {
                    failed: batch.len(),
                    ..JevRoundOutcome::default()
                };
            };
            rank_batch(&db, &session, &client, api_key.as_deref(), batch, now).await
        }));
    }
    for task in tasks {
        match task.await {
            Ok(partial) => {
                outcome.written += partial.written;
                outcome.skipped += partial.skipped;
                outcome.failed += partial.failed;
            }
            Err(_) => outcome.failed += 1,
        }
    }
    outcome
}

/// 逐封脱敏并组装 `state`：返回 `(state 字段表, 失败条数)`。
///
/// 脱敏会话是串行的本地服务调用，故整批一次性持锁完成后再释放，
/// 让后面的判定请求（网络 IO）可以并行。
async fn redact_batch(
    session: &Arc<tokio::sync::Mutex<crate::ai::DeidSession>>,
    keys: &[String],
    batch: &[JevItem],
    now: i64,
) -> (serde_json::Map<String, Value>, usize) {
    let mut state_map = serde_json::Map::new();
    let mut failed = 0_usize;
    let mut guard = session.lock().await;
    for (key, item) in keys.iter().zip(batch.iter()) {
        let text = match crate::ai::prepare_ai_text(
            &mut guard,
            crate::ai::DeidSubject::Message {
                message_id: item.message_id,
            },
            &item.text,
        )
        .await
        {
            Ok(text) => text,
            Err(error) => {
                eprintln!(
                    "[jev] 脱敏失败 {}：{}",
                    item.message_id,
                    crate::ai::deid_gate_error(&error)
                );
                mark_failed(item.message_id, now);
                failed += 1;
                continue;
            }
        };
        state_map.insert(key.clone(), Value::String(text));
    }
    (state_map, failed)
}

/// 判定并写入一批；单条失败只影响该条。
async fn rank_batch(
    db: &mailbox_storage::DbService,
    session: &Arc<tokio::sync::Mutex<crate::ai::DeidSession>>,
    client: &mailbox_core::JevClientConfig,
    api_key: Option<&str>,
    batch: Vec<JevItem>,
    now: i64,
) -> JevRoundOutcome {
    let mut outcome = JevRoundOutcome::default();
    if jev_rate_limited_seconds(now_epoch_secs()) > 0 {
        outcome.skipped += batch.len();
        return outcome;
    }
    let keys: Vec<String> = (1..=batch.len()).map(|index| format!("m{index}")).collect();
    let stage = batch[0].stage;
    let (state_map, redact_failed) = redact_batch(session, &keys, &batch, now).await;
    outcome.failed += redact_failed;
    if state_map.is_empty() {
        return outcome;
    }
    // 失败项保持原索引但不生成问题，避免网关对缺失 state 做默认推断。
    let successful_keys: Vec<String> = keys
        .iter()
        .filter(|key| state_map.contains_key(*key))
        .cloned()
        .collect();
    let redacted_state = Value::Object(state_map);
    let questions = jev_questions(&successful_keys, stage);
    let authorization = session.lock().await.jev_send_authorization();
    // 脱敏/会话锁等待期间可能已有其他批次收到 429；真正外发前再看全局暂停。
    if jev_rate_limited_seconds(now_epoch_secs()) > 0 {
        outcome.skipped += batch.len().saturating_sub(redact_failed);
        return outcome;
    }
    let answers = {
        match crate::ai::llm_send_jev_authorized(
            &authorization,
            client,
            api_key,
            &redacted_state,
            &questions,
        )
        .await
        {
            Ok(answers) => {
                // 较早请求可能在另一请求429后才成功；不能抹掉仍有效的全局暂停。
                clear_rate_limit_after_success();
                answers
            }
            Err(error) => {
                eprintln!(
                    "[jev] 判定请求失败（{} 封）：{}",
                    successful_keys.len(),
                    error
                );
                if is_rate_limited(&error) {
                    // 通道级限流：不罚单封冷却（下一轮还要重试它们），只做全局暂停。
                    note_rate_limit(now_epoch_secs());
                } else {
                    for (key, item) in keys.iter().zip(&batch) {
                        if redacted_state.get(key).is_some() {
                            mark_failed(item.message_id, now);
                        }
                    }
                }
                outcome.failed += successful_keys.len();
                return outcome;
            }
        }
    };
    let persisted = persist_answers(
        db,
        &client.model,
        &keys,
        &batch,
        &redacted_state,
        &answers,
        now,
    )
    .await;
    outcome.written += persisted.written;
    outcome.skipped += persisted.skipped;
    outcome.failed += persisted.failed;
    outcome
}

#[cfg(test)]
mod tests;
