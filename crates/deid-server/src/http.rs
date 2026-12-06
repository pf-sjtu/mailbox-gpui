//! axum 路由：`GET /v1/health`（免鉴权）与 `POST /v1/detect`（Bearer）。
//!
//! 日志卫生：只记 `text_len`/`latency_ms`/类别计数/错误码，绝不记录原文或实体文本。

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tracing::info;

use mailbox_deid::types::{Detector as DetectorKind, Entity, Kind};
use mailbox_deid::{DetectOpts, Detector};

use crate::{MAX_TEXT_CHARS, MERGE_VERSION, PROTOCOL_VERSION, RULES_VERSION, policy_version};

/// 服务共享状态。
#[derive(Default)]
pub struct DetectionActivityState {
    active: usize,
    closing: bool,
}

/// 服务共享状态。
pub struct AppState {
    /// 期望的 Bearer token。
    pub token: String,
    /// 检测器（规则 + 可选 NER）。
    pub detector: Detector,
    /// `min_score` 默认值。
    pub min_score_default: f32,
    /// 延迟门禁告警：最近 `PERF_WINDOW` 次 detect 的 p95 超 `PERF_P95_BUDGET_MS` 置位。
    pub perf_warning: AtomicBool,
    /// 最近 detect 端到端延迟滑动窗口（毫秒）。
    pub recent_latencies: Mutex<VecDeque<f64>>,
    /// 服务启动基准时间。
    pub started_at: Instant,
    /// 最近一次 `/v1/detect` 活动相对 `started_at` 的毫秒偏移。
    pub last_activity_ms: AtomicU64,
    /// 有效请求排队/推理期间的保护计数；与活动时间在同一锁下更新和读取。
    pub active_detects: Mutex<DetectionActivityState>,
}

impl AppState {
    /// 记录一次有效脱敏请求，刷新空闲自退计时器。
    pub fn touch_activity(&self) {
        let _active = self.lock_activity();
        self.record_activity();
    }

    fn record_activity(&self) {
        let elapsed_ms = u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_activity_ms.store(elapsed_ms, Ordering::Release);
    }

    fn lock_activity(&self) -> std::sync::MutexGuard<'_, DetectionActivityState> {
        self.active_detects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn begin_detection(self: &Arc<Self>) -> Option<DetectionActivity> {
        let mut active = self.lock_activity();
        if active.closing {
            return None;
        }
        active.active += 1;
        self.record_activity();
        Some(DetectionActivity {
            state: self.clone(),
        })
    }

    /// 在许可入口同一把锁下提交关停；已获许可的请求阻止关停，新请求随后拒绝。
    pub(crate) fn commit_idle_shutdown(&self, timeout: Duration) -> bool {
        let mut activity = self.lock_activity();
        if activity.closing {
            return true;
        }
        if activity.active == 0 && self.elapsed_since_activity() >= timeout {
            activity.closing = true;
            return true;
        }
        false
    }

    /// 无在途有效推理时，距最近有效请求完成的空闲时长；在途时为零。
    #[must_use]
    pub fn idle_elapsed(&self) -> Duration {
        let active = self.lock_activity();
        if active.active > 0 {
            return Duration::ZERO;
        }
        self.elapsed_since_activity()
    }

    fn elapsed_since_activity(&self) -> Duration {
        let now_ms = u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
        let last_ms = self.last_activity_ms.load(Ordering::Acquire);
        Duration::from_millis(now_ms.saturating_sub(last_ms))
    }
}

/// 令牌随阻塞任务存活，客户端取消请求也不能撤销仍在推理中的保护。
struct DetectionActivity {
    state: Arc<AppState>,
}

impl Drop for DetectionActivity {
    fn drop(&mut self) {
        let mut active = self.state.lock_activity();
        self.state.record_activity();
        active.active -= 1;
    }
}

/// 延迟门禁窗口大小。
const PERF_WINDOW: usize = 100;
/// p95 预算（spec：512 字符 NPU 路径 p95 ≤150ms）。
const PERF_P95_BUDGET_MS: f64 = 150.0;

/// 构建路由。
pub fn router(state: Arc<AppState>) -> Router {
    let authed = Router::new()
        .route("/v1/detect", post(detect))
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), auth));
    Router::new()
        .route("/v1/health", get(health))
        .merge(authed)
        .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024))
        .with_state(state)
}

// ---------- DTO ----------

/// `/v1/detect` 请求体。
#[derive(Debug, Deserialize)]
pub struct DetectRequest {
    /// 待检测文本（≤ `200_000` 字符）。
    pub text: String,
    /// 只返回列出的类别。
    #[serde(default)]
    pub categories: Option<Vec<Kind>>,
    /// 覆盖默认 `min_score`。
    #[serde(default)]
    pub min_score: Option<f32>,
    /// 预留：语言提示（v1 不使用）。
    #[serde(default)]
    #[allow(dead_code)]
    pub language_hint: Option<String>,
}

/// 线上实体 DTO：EMAIL 带 `local_end`，URL 带 `host_end`，其余省略。
#[derive(Debug, Serialize)]
struct EntityDto {
    start: u32,
    end: u32,
    kind: Kind,
    text: String,
    score: f32,
    detector: DetectorKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_end: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host_end: Option<u32>,
}

impl From<&Entity> for EntityDto {
    fn from(e: &Entity) -> Self {
        let (local_end, host_end) = match e.kind {
            Kind::Email => (Some(e.split), None),
            Kind::Url => (None, Some(e.split)),
            _ => (None, None),
        };
        Self {
            start: e.start,
            end: e.end,
            kind: e.kind,
            text: e.text.clone(),
            score: e.score,
            detector: e.detector,
            local_end,
            host_end,
        }
    }
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    protocol_version: &'static str,
    model_version: String,
    policy_version: String,
    rules_version: &'static str,
    merge_version: &'static str,
    npu_active: bool,
    degraded: bool,
    perf_warning: bool,
}

#[derive(Debug, Serialize)]
struct DetectResponse {
    entities: Vec<EntityDto>,
    protocol_version: &'static str,
    model_version: String,
    policy_version: String,
    rules_version: &'static str,
    npu_active: bool,
    degraded: bool,
    perf_warning: bool,
    latency_ms: f64,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
}

fn error(status: StatusCode, code: &'static str) -> Response {
    (status, Json(ErrorBody { code })).into_response()
}

// ---------- handlers ----------

async fn health(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    let model_version = state.detector.model_version().to_owned();
    Json(HealthResponse {
        status: "ok",
        protocol_version: PROTOCOL_VERSION,
        policy_version: policy_version(&model_version),
        model_version,
        rules_version: RULES_VERSION,
        merge_version: MERGE_VERSION,
        npu_active: state.detector.npu_active(),
        degraded: !state.detector.has_ner(),
        perf_warning: state.perf_warning.load(Ordering::Relaxed),
    })
}

/// Bearer 鉴权中间件：token 缺失/错误 → 401，不读请求体。
async fn auth(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| token_eq(t, &state.token));
    if ok {
        next.run(req).await
    } else {
        info!(code = "DEID_UNAUTHORIZED", "拒绝未鉴权请求");
        error(StatusCode::UNAUTHORIZED, "DEID_UNAUTHORIZED")
    }
}

/// 常量时间比较，避免时序侧信道。
fn token_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

async fn detect(State(state): State<Arc<AppState>>, body: axum::body::Bytes) -> Response {
    let started = Instant::now();
    let req: DetectRequest = if let Ok(r) = serde_json::from_slice(&body) {
        r
    } else {
        info!(code = "DEID_BAD_REQUEST", "请求体 JSON 解析失败");
        return error(StatusCode::BAD_REQUEST, "DEID_BAD_REQUEST");
    };
    let text_len = req.text.chars().count();
    if text_len > MAX_TEXT_CHARS {
        info!(text_len, code = "DEID_INPUT_TOO_LARGE", "输入超限");
        return error(StatusCode::PAYLOAD_TOO_LARGE, "DEID_INPUT_TOO_LARGE");
    }

    let opts = DetectOpts {
        categories: req.categories.clone(),
        min_score: req.min_score.unwrap_or(state.min_score_default),
    };
    // ort 推理是阻塞调用，移出 async 执行器。
    let state2 = state.clone();
    let Some(activity) = state.begin_detection() else {
        let mut response = error(StatusCode::SERVICE_UNAVAILABLE, "DEID_SHUTTING_DOWN");
        response.headers_mut().insert(
            header::RETRY_AFTER,
            axum::http::HeaderValue::from_static("1"),
        );
        return response;
    };
    let result = match tokio::task::spawn_blocking(move || {
        let _activity = activity;
        state2.detector.detect(&req.text, &opts)
    })
    .await
    {
        Ok(r) => r,
        Err(e) => {
            info!(code = "DEID_INTERNAL", error = %e, "detect 任务失败");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "DEID_INTERNAL");
        }
    };

    let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
    // 滑动窗口 p95 门禁：窗口满后逐请求刷新 perf_warning（回落可恢复）。
    if let Ok(mut window) = state.recent_latencies.lock() {
        window.push_back(latency_ms);
        while window.len() > PERF_WINDOW {
            window.pop_front();
        }
        if window.len() == PERF_WINDOW {
            let mut sorted: Vec<f64> = window.iter().copied().collect();
            sorted.sort_by(f64::total_cmp);
            let p95 = sorted[PERF_WINDOW * 95 / 100 - 1];
            state
                .perf_warning
                .store(p95 > PERF_P95_BUDGET_MS, Ordering::Relaxed);
        }
    }
    let mut kind_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for e in &result.entities {
        *kind_counts.entry(kind_name(e.kind)).or_default() += 1;
    }
    info!(
        text_len,
        latency_ms,
        entity_count = result.entities.len(),
        degraded = result.degraded,
        kind_counts = ?kind_counts,
        "detect"
    );

    Json(DetectResponse {
        entities: result.entities.iter().map(EntityDto::from).collect(),
        protocol_version: PROTOCOL_VERSION,
        model_version: result.model_version.clone(),
        policy_version: policy_version(&result.model_version),
        rules_version: RULES_VERSION,
        npu_active: result.npu_active,
        degraded: result.degraded,
        perf_warning: state.perf_warning.load(Ordering::Relaxed),
        latency_ms,
    })
    .into_response()
}

/// `Kind` 的稳定大写名（日志计数用，与 JSON 序列化一致）。
fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Person => "PERSON",
        Kind::Phone => "PHONE",
        Kind::Email => "EMAIL",
        Kind::IdCard => "ID_CARD",
        Kind::BankCard => "BANK_CARD",
        Kind::Passport => "PASSPORT",
        Kind::Uscc => "USCC",
        Kind::Address => "ADDRESS",
        Kind::Org => "ORG",
        Kind::Position => "POSITION",
        Kind::Ip => "IP",
        Kind::Url => "URL",
        Kind::ImAccount => "IM_ACCOUNT",
        Kind::SecuritiesAccount => "SECURITIES_ACCOUNT",
        Kind::Other => "OTHER",
    }
}
