//! HTTP 层集成测试：回环绑定、Bearer 鉴权、413 上限、字段结构、日志卫生。
//!
//! 全部走纯规则降级路径（无模型/DLL），不要求 NPU 环境。

use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use mailbox_deid_server::{MAX_TEXT_CHARS, build_state, check_loopback, spawn};
use serde_json::{Value, json};

const TOKEN: &str = "integration-test-token-0123456789";

async fn start() -> SocketAddr {
    let state = build_state(TOKEN.to_owned(), mailbox_deid::Detector::rules_only(), 0.5);
    spawn(state, "127.0.0.1", 0)
        .await
        .expect("启动测试服务失败")
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_is_unauthenticated_and_structured() {
    let addr = start().await;
    let resp = client()
        .get(format!("http://{addr}/v1/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.unwrap();
    assert!(body["protocol_version"].as_str().unwrap().starts_with("1."));
    for key in [
        "status",
        "model_version",
        "policy_version",
        "rules_version",
        "npu_active",
        "degraded",
        "perf_warning",
    ] {
        assert!(body.get(key).is_some(), "health 缺字段 {key}");
    }
    // 纯规则模式：degraded=true，npu_active=false。
    assert_eq!(body["degraded"], true);
    assert_eq!(body["npu_active"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detect_requires_bearer() {
    let addr = start().await;
    let url = format!("http://{addr}/v1/detect");
    let payload = json!({ "text": "手机 13800138000" });

    // 无 token → 401
    let resp = client().post(&url).json(&payload).send().await.unwrap();
    assert_eq!(resp.status(), 401);
    assert_eq!(
        resp.json::<Value>().await.unwrap()["code"],
        "DEID_UNAUTHORIZED"
    );

    // 错误 token → 401
    let resp = client()
        .post(&url)
        .bearer_auth("wrong-token")
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detect_returns_entities_with_splits() {
    let addr = start().await;
    let text = "请联系 user@example.com 或访问 https://example.com/a?b=1，手机 13800138000";
    let resp = client()
        .post(format!("http://{addr}/v1/detect"))
        .bearer_auth(TOKEN)
        .json(&json!({ "text": text }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.unwrap();

    for key in [
        "entities",
        "protocol_version",
        "model_version",
        "policy_version",
        "rules_version",
        "npu_active",
        "degraded",
        "perf_warning",
        "latency_ms",
    ] {
        assert!(body.get(key).is_some(), "detect 响应缺字段 {key}");
    }
    assert!(body["latency_ms"].as_f64().unwrap() >= 0.0);

    let entities = body["entities"].as_array().unwrap();
    let email = entities
        .iter()
        .find(|e| e["kind"] == "EMAIL")
        .expect("缺 EMAIL 实体");
    assert!(email["local_end"].is_u64(), "EMAIL 缺 local_end");
    let url_e = entities
        .iter()
        .find(|e| e["kind"] == "URL")
        .expect("缺 URL 实体");
    assert!(url_e["host_end"].is_u64(), "URL 缺 host_end");

    // 偏移是 char 偏移且能切回原文。
    let chars: Vec<char> = text.chars().collect();
    for e in entities {
        let (s, t) = (
            usize::try_from(e["start"].as_u64().unwrap()).unwrap(),
            usize::try_from(e["end"].as_u64().unwrap()).unwrap(),
        );
        assert!(s < t && t <= chars.len());
        let span: String = chars[s..t].iter().collect();
        assert_eq!(span, e["text"].as_str().unwrap());
    }
    assert!(entities.iter().any(|e| e["kind"] == "PHONE"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversized_input_returns_413() {
    let addr = start().await;
    let text = "测".repeat(MAX_TEXT_CHARS + 1);
    let resp = client()
        .post(format!("http://{addr}/v1/detect"))
        .bearer_auth(TOKEN)
        .json(&json!({ "text": text }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 413);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["code"], "DEID_INPUT_TOO_LARGE");
}

#[test]
fn non_loopback_bind_rejected() {
    assert!(check_loopback("127.0.0.1").is_ok());
    assert!(check_loopback("::1").is_ok());
    assert!(check_loopback("localhost").is_ok());
    assert!(check_loopback("0.0.0.0").is_err());
    assert!(check_loopback("192.168.1.10").is_err());
    assert!(check_loopback("not-an-ip").is_err());
}

// ---------- 日志卫生 ----------

/// 共享 buffer writer：把 tracing fmt 输出导入内存。
#[derive(Clone)]
struct SharedBuf(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn logs_do_not_contain_pii() {
    let buf = SharedBuf(Arc::new(Mutex::new(Vec::new())));
    let writer = buf.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .finish();
    // 全局 subscriber 只能注册一次：本测试是唯一做日志断言的测试。
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        return; // 已有 subscriber（不应发生），跳过断言
    }

    let addr = start().await;
    let secret_phone = "13912345678";
    let secret_mail = "very.secret@pii.example";
    let text = format!("机密内容 {secret_phone} 与 {secret_mail} 不得出现在日志");
    let resp = client()
        .post(format!("http://{addr}/v1/detect"))
        .bearer_auth(TOKEN)
        .json(&json!({ "text": text }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    // 确认真的检测到了，避免日志为空导致假阳性。
    let body: Value = resp.json().await.unwrap();
    assert!(!body["entities"].as_array().unwrap().is_empty());

    // 给 spawn_blocking/worker 线程上的 info! 一点落盘时间。
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let logs = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    assert!(!logs.contains(secret_phone), "日志泄露手机号: {logs}");
    assert!(!logs.contains(secret_mail), "日志泄露邮箱: {logs}");
    assert!(!logs.contains("机密内容"), "日志泄露原文: {logs}");
    assert!(!logs.contains(TOKEN), "日志泄露 token: {logs}");
}
#[path = "support/b5b_file_config.rs"]
mod b5b_file_config;
