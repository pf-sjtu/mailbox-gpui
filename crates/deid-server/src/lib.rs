//! `deid-server`：独立本地脱敏检测 HTTP 服务（通用，非 mailbox 专有）。
//!
//! - 仅监听回环地址；`/v1/health` 免鉴权，其余端点要求 `Bearer` token；
//! - token 来源：`keyring` / `file:<path>` / `env:<VAR>`；
//! - `require_npu`（默认 true）时 NER 三桶必须全部落 QNN EP，否则拒绝启动；
//! - 日志只记录长度/耗时/类别计数/错误码，永不记录原文。
//! - 默认 900s 无有效 detect 自动退出；排队/推理期间不退出，完成后重新计时。
//!   health、未鉴权、无效 JSON 与超限请求不续期；HTTP 取消不撤销在途推理保护。

pub mod config;
pub mod heal;
pub mod http;
pub mod manifest;
pub mod token;

#[cfg(test)]
mod idle_boundary_tests;

use std::net::SocketAddr;
use std::sync::Arc;

/// 协议主版本；客户端校验 major 兼容。
pub const PROTOCOL_VERSION: &str = "1.0";
/// 规则集版本（变更规则时递增——`message_deid` 档案按 `policy_version` 隔离，
/// 不递增则旧规则写的档案会继续命中并泄漏新规则已覆盖的实体）。
pub const RULES_VERSION: &str = "rules2";
/// 合并策略版本。
pub const MERGE_VERSION: &str = "merge1";
/// 单请求文本上限（字符数）。
pub const MAX_TEXT_CHARS: usize = 200_000;

/// 组装 `policy_version`：`{rules_version}+{model_version}+{merge版本}`。
#[must_use]
pub fn policy_version(model_version: &str) -> String {
    format!(
        "{RULES_VERSION}+{}+{MERGE_VERSION}",
        if model_version.is_empty() {
            "none"
        } else {
            model_version
        }
    )
}

/// 启动校验：绑定地址必须是回环。
///
/// # Errors
///
/// 非回环地址或无法解析时返回错误信息。
pub fn check_loopback(bind: &str) -> Result<std::net::IpAddr, String> {
    if bind == "localhost" {
        return Ok(std::net::IpAddr::from([127, 0, 0, 1]));
    }
    let ip: std::net::IpAddr = bind
        .parse()
        .map_err(|_| format!("绑定地址 {bind:?} 不是合法 IP（仅允许回环地址）"))?;
    if ip.is_loopback() {
        Ok(ip)
    } else {
        Err(format!("拒绝启动：绑定地址 {ip} 不是回环地址"))
    }
}

/// 构建完整服务状态。
#[must_use]
pub fn build_state(
    token: String,
    detector: mailbox_deid::Detector,
    min_score: f32,
) -> Arc<http::AppState> {
    Arc::new(http::AppState {
        token,
        detector,
        min_score_default: min_score,
        perf_warning: std::sync::atomic::AtomicBool::new(false),
        recent_latencies: std::sync::Mutex::new(std::collections::VecDeque::new()),
        started_at: std::time::Instant::now(),
        last_activity_ms: std::sync::atomic::AtomicU64::new(0),
        active_detects: std::sync::Mutex::default(),
    })
}

/// 在已绑定的 listener 上启动服务（默认 15 分钟无 `/v1/detect` 请求自动优雅退出）。
///
/// # Errors
///
/// `axum::serve` 失败时返回。
pub async fn serve_on(
    listener: tokio::net::TcpListener,
    state: Arc<http::AppState>,
) -> std::io::Result<()> {
    serve_on_with_idle(
        listener,
        state,
        Some(std::time::Duration::from_secs(
            config::DEFAULT_IDLE_TIMEOUT_SECS,
        )),
    )
    .await
}

/// 在已绑定的 listener 上启动服务，支持自定义空闲退出超时（`None` 表示永不空闲退出）。
///
/// # Errors
///
/// `axum::serve` 失败时返回。
pub async fn serve_on_with_idle(
    listener: tokio::net::TcpListener,
    state: Arc<http::AppState>,
    idle_timeout: Option<std::time::Duration>,
) -> std::io::Result<()> {
    let monitor = state.clone();
    axum::serve(listener, http::router(state))
        .with_graceful_shutdown(wait_for_idle_shutdown(monitor, idle_timeout))
        .await
}

async fn wait_for_idle_shutdown(
    state: Arc<http::AppState>,
    idle_timeout: Option<std::time::Duration>,
) {
    let Some(timeout) = idle_timeout.filter(|d| !d.is_zero()) else {
        std::future::pending::<()>().await;
        return;
    };
    loop {
        let elapsed = state.idle_elapsed();
        if state.commit_idle_shutdown(timeout) {
            tracing::info!(
                idle_secs = elapsed.as_secs(),
                "deid-server 空闲超时，优雅退出"
            );
            return;
        }
        let remaining = timeout
            .saturating_sub(elapsed)
            .max(std::time::Duration::from_millis(10));
        tokio::time::sleep(remaining).await;
    }
}

/// 供测试使用：在任意回环端口拉起服务，返回实际地址。
///
/// # Errors
///
/// 绑定失败或非回环地址时报错。
pub async fn spawn(
    state: Arc<http::AppState>,
    bind: &str,
    port: u16,
) -> Result<SocketAddr, String> {
    let ip = check_loopback(bind)?;
    let listener = tokio::net::TcpListener::bind((ip, port))
        .await
        .map_err(|e| format!("绑定失败: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    tokio::spawn(serve_on(listener, state));
    Ok(addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serve_on_with_idle_exits_after_inactivity_and_resets_on_detect() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let state = build_state(
            "test-token".to_owned(),
            mailbox_deid::Detector::rules_only(),
            0.5,
        );
        let server = tokio::spawn(serve_on_with_idle(
            listener,
            state.clone(),
            Some(std::time::Duration::from_millis(500)),
        ));

        // 约 220ms 时发送一次 detect 请求，刷新空闲超时。
        let client = reqwest::Client::new();
        tokio::time::sleep(std::time::Duration::from_millis(220)).await;
        assert!(!server.is_finished());
        let resp = client
            .post(format!("http://{addr}/v1/detect"))
            .bearer_auth("test-token")
            .json(&serde_json::json!({ "text": "联系 13912345678" }))
            .send()
            .await
            .expect("detect ok");
        assert!(resp.status().is_success());

        // 若未重置，500ms 时应已退出；因刚刚 detect 过，再等待 320ms（累计 >540ms）仍存活。
        tokio::time::sleep(std::time::Duration::from_millis(320)).await;
        assert!(!server.is_finished(), "activity must extend idle window");

        // 再等待超过 500ms，服务应自动优雅退出。
        tokio::time::timeout(std::time::Duration::from_secs(2), server)
            .await
            .expect("idle shutdown completes")
            .expect("join")
            .expect("serve ok");
    }
}
