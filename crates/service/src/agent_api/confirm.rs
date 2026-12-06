use super::{ApiError, Reply, lock, transport::Api};
use crate::platform::AppEvent;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, watch};
use uuid::Uuid;

/// 桌面窗口允许提交的决定。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfirmationDecision {
    /// 执行被冻结的操作。
    Approve,
    /// 将冻结的发送内容保存为草稿。
    SaveDraft,
    /// 拒绝本次请求。
    Reject,
}

/// 供桌面窗口展示的冻结内容。
#[derive(Clone, Debug)]
pub enum ConfirmationSummary {
    /// 待发送内容。
    Send {
        /// 发件账户与身份。
        from: String,
        /// 收件地址。
        to: Vec<String>,
        /// 抄送地址。
        cc: Vec<String>,
        /// 密送地址。
        bcc: Vec<String>,
        /// 主题。
        subject: String,
        /// 纯文本预览。
        body: String,
        /// HTML 源码，按纯文本展示。
        html: Option<String>,
        /// 附件名称。
        attachments: Vec<String>,
    },
    /// 待移入已删除文件夹的邮件。
    Delete {
        /// 全部邮件数量。
        count: usize,
        /// 前几封邮件的主题和发件人。
        preview: Vec<(String, String)>,
    },
}

/// 正在等待桌面用户决定的操作。
#[derive(Clone, Debug)]
pub struct PendingConfirmation {
    /// 关联确认及发送意图的唯一标识。
    pub id: Uuid,
    /// 接受决定的最后时刻。
    pub deadline: Instant,
    /// 冻结预览。
    pub summary: ConfirmationSummary,
}

impl PendingConfirmation {
    /// 剩余等待秒数，向上取整。
    #[must_use]
    pub fn seconds_left(&self) -> u64 {
        let left = self.deadline.saturating_duration_since(Instant::now());
        left.as_secs() + u64::from(left.subsec_nanos() != 0)
    }
}

struct Waiting {
    card: PendingConfirmation,
    decision: oneshot::Sender<ConfirmationDecision>,
}

struct Entry {
    id: Uuid,
    fingerprint: [u8; 32],
    result: watch::Sender<Option<Reply>>,
    waiting: Option<Waiting>,
    executing: bool,
    /// 用户批准并已执行的结果需保留，防止重试重复发送或删除。
    approved: bool,
}

#[derive(Default)]
struct Queue {
    records: HashMap<String, Entry>,
    waiting: VecDeque<String>,
}

#[derive(Default)]
pub(super) struct Confirmations(Mutex<Queue>);

const REQUEST_LIMIT: usize = 2048;
const ACTIVE_LIMIT: usize = 12;

impl Confirmations {
    pub(super) fn first(&self) -> Option<PendingConfirmation> {
        let queue = lock(&self.0);
        queue
            .waiting
            .iter()
            .filter_map(|key| queue.records[key].waiting.as_ref())
            .find(|waiting| waiting.card.deadline > Instant::now())
            .map(|waiting| waiting.card.clone())
    }

    pub(super) fn resolve(&self, id: Uuid, decision: ConfirmationDecision) -> bool {
        let mut queue = lock(&self.0);
        let Some(index) = queue
            .waiting
            .iter()
            .position(|key| queue.records[key].id == id)
        else {
            return false;
        };
        let key = queue.waiting[index].clone();
        let entry = queue.records.get_mut(&key).expect("queued confirmation");
        let Some(waiting) = entry.waiting.as_ref() else {
            return false;
        };
        if waiting.card.deadline <= Instant::now()
            || (decision == ConfirmationDecision::SaveDraft
                && matches!(waiting.card.summary, ConfirmationSummary::Delete { .. }))
        {
            return false;
        }
        let waiting = entry.waiting.take().expect("waiting confirmation");
        queue.waiting.remove(index);
        waiting.decision.send(decision).is_ok()
    }

    pub(super) fn cancel_all(&self, error: ApiError) -> bool {
        let mut queue = lock(&self.0);
        queue.waiting.clear();
        let mut changed = false;
        for entry in queue.records.values_mut() {
            entry.waiting = None;
            if !entry.executing && entry.result.borrow().is_none() {
                entry.result.send_replace(Some(Err(error)));
                changed = true;
            }
        }
        changed
    }

    fn finish(&self, key: &str, reply: Reply) {
        let mut queue = lock(&self.0);
        queue.waiting.retain(|item| item != key);
        let Some(entry) = queue.records.get_mut(key) else {
            return;
        };
        entry.waiting = None;
        entry.executing = false;
        let approved = entry.approved;
        if entry.result.borrow().is_none() {
            entry.result.send_replace(Some(reply));
        }
        // 未批准执行（拒绝、超时、存为草稿、执行前失败）不占用幂等键，原样重试会重新请求确认；
        // 批准并执行的结果保留，保证同一请求不会重复发送或删除。
        if !approved {
            queue.records.remove(key);
        }
    }

    fn show(
        &self,
        key: &str,
        summary: ConfirmationSummary,
        timeout: Duration,
    ) -> Option<(Uuid, Instant, oneshot::Receiver<ConfirmationDecision>)> {
        let mut queue = lock(&self.0);
        let entry = queue.records.get_mut(key)?;
        if entry.result.borrow().is_some() {
            return None;
        }
        let (decision, receiver) = oneshot::channel();
        let id = entry.id;
        let deadline = Instant::now() + timeout;
        entry.waiting = Some(Waiting {
            card: PendingConfirmation {
                id,
                deadline,
                summary,
            },
            decision,
        });
        queue.waiting.push_back(key.to_owned());
        Some((id, deadline, receiver))
    }

    fn claim(&self, key: &str, approved: bool) -> bool {
        let mut queue = lock(&self.0);
        let entry = queue.records.get_mut(key).expect("registered confirmation");
        if entry.result.borrow().is_some() {
            return false;
        }
        entry.executing = true;
        entry.approved = approved;
        true
    }
}

fn request_key(method: &str, params: &Value) -> Result<(String, [u8; 32]), ApiError> {
    let mut payload = params.as_object().ok_or_else(ApiError::invalid)?.clone();
    let explicit = payload.remove("requestId");
    payload.remove("timeoutSec");
    let fingerprint: [u8; 32] =
        Sha256::digest(Value::Object(payload).to_string().as_bytes()).into();
    let key = match explicit {
        Some(Value::String(id)) if !id.is_empty() && id.len() <= 128 => format!("{method}:id:{id}"),
        Some(_) => return Err(ApiError::invalid()),
        None => {
            use base64::Engine as _;
            let digest = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(fingerprint);
            format!("{method}:payload:{digest}")
        }
    };
    Ok((key, fingerprint))
}

pub(super) fn timeout(params: &Value) -> Result<Duration, ApiError> {
    let seconds = params
        .get("timeoutSec")
        .map_or(Some(300), Value::as_u64)
        .filter(|seconds| (1..=900).contains(seconds))
        .ok_or_else(ApiError::invalid)?;
    Ok(Duration::from_secs(seconds))
}

pub(super) async fn request<P, A, F>(
    api: &Arc<Api>,
    method: &str,
    params: &Value,
    prepare: P,
) -> Reply
where
    P: Future<Output = Result<(ConfirmationSummary, A), ApiError>> + Send + 'static,
    A: FnOnce(ConfirmationDecision, Uuid) -> F + Send + 'static,
    F: Future<Output = Reply> + Send + 'static,
{
    let timeout = timeout(params)?;
    let (key, fingerprint) = request_key(method, params)?;
    let mut receiver = {
        let mut queue = lock(&api.confirmations.0);
        if let Some(existing) = queue.records.get(&key) {
            if existing.fingerprint != fingerprint {
                return Err(ApiError::new(
                    "REQUEST_ID_CONFLICT",
                    "This requestId was used with different parameters.",
                ));
            }
            existing.result.subscribe()
        } else {
            if queue.records.len() >= REQUEST_LIMIT
                || queue
                    .records
                    .values()
                    .filter(|entry| entry.result.borrow().is_none())
                    .count()
                    >= ACTIVE_LIMIT
            {
                return Err(ApiError::new(
                    "CONFIRMATION_LIMIT",
                    "The confirmation queue or session history is full.",
                ));
            }
            let (result, receiver) = watch::channel(None);
            queue.records.insert(
                key.clone(),
                Entry {
                    id: Uuid::new_v4(),
                    fingerprint,
                    result,
                    waiting: None,
                    executing: false,
                    approved: false,
                },
            );
            let api = api.clone();
            tokio::spawn(async move {
                let outcome = run(&api, &key, timeout, prepare).await;
                api.confirmations.finish(&key, outcome);
                api.host.emit(AppEvent::AgentConfirmChanged);
            });
            receiver
        }
    };
    let reply = receiver
        .wait_for(Option::is_some)
        .await
        .map_err(|_| ApiError::unavailable())?;
    reply
        .clone()
        .unwrap_or_else(|| Err(ApiError::unavailable()))
}

async fn run<P, A, F>(api: &Api, key: &str, timeout: Duration, prepare: P) -> Reply
where
    P: Future<Output = Result<(ConfirmationSummary, A), ApiError>>,
    A: FnOnce(ConfirmationDecision, Uuid) -> F,
    F: Future<Output = Reply>,
{
    api.check_active()?;
    let lock_epoch = crate::model_lock_epoch();
    let (summary, action) = prepare.await?;
    api.check_active()?;
    if lock_epoch.is_none() || lock_epoch != crate::model_lock_epoch() {
        return Err(ApiError::locked());
    }
    let (id, deadline, decision) = api
        .confirmations
        .show(key, summary, timeout)
        .ok_or_else(ApiError::unavailable)?;
    api.host.emit(AppEvent::AgentConfirmRequested(id));
    crate::tray::request_wakeup_main_window();
    let decision = match tokio::time::timeout_at(deadline.into(), decision).await {
        Err(_) => return Ok(json!({"status":"timeout","confirmationId":id})),
        Ok(Err(_)) => return Err(ApiError::unavailable()),
        Ok(Ok(decision)) => decision,
    };
    if decision == ConfirmationDecision::Reject {
        return Ok(json!({"status":"rejected","confirmationId":id}));
    }
    api.host.emit(AppEvent::AgentConfirmChanged);
    api.check_active()?;
    if lock_epoch != crate::model_lock_epoch() {
        return Err(ApiError::locked());
    }
    if !api
        .confirmations
        .claim(key, decision == ConfirmationDecision::Approve)
    {
        return Err(ApiError::unavailable());
    }
    action(decision, id).await
}
