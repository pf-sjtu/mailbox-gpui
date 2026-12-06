#![allow(clippy::disallowed_methods, reason = "测试 core 自身的 HTTP 发送边界")]

use super::{REQUESTS, send_llm_structured_json_guarded};
use crate::{
    AppConfig, AppError, LlmChatMessage, LlmChatRequest, LlmClientConfig, LlmRole,
    message_summary_submit_tool,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

async fn loopback_model(
    disable_after_first: Option<Arc<AtomicBool>>,
) -> (
    LlmClientConfig,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = LlmClientConfig::from_app_config(&AppConfig::default());
    config.base_url = format!("http://{}/v1/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    config.timeout = Duration::from_secs(2);
    let requests = Arc::new(AtomicUsize::new(0));
    let capture = Arc::clone(&requests);
    let server = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut content_length = None;
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut payload = vec![0; content_length.unwrap()];
            stream.read_exact(&mut payload).await.unwrap();
            let request_number = capture.fetch_add(1, Ordering::Relaxed);
            let body = if request_number == 0
                && let Some(enabled) = &disable_after_first
            {
                enabled.store(false, Ordering::Release);
                r#"{"choices":[{"message":{"content":"{}"}}]}"#
            } else {
                r#"{"choices":[{"message":{"content":"{\"bullets\":[\"local fixture\"]}"}}]}"#
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
    });
    (config, requests, server)
}

fn synthetic_request() -> LlmChatRequest {
    LlmChatRequest::chat(
        "local-fixture",
        vec![LlmChatMessage::new(LlmRole::User, "synthetic input")],
        100,
        "0.2",
    )
}

fn gate_error() -> AppError {
    AppError::validation("TEST_GATE_CLOSED", "loopback gate closed")
}

#[tokio::test]
async fn llm_dispatch_gate_rechecks_after_waiting_for_transport() {
    let (config, requests, server) = loopback_model(None).await;
    let permit = REQUESTS
        .get_or_init(|| tokio::sync::Semaphore::new(2))
        .acquire_many(2)
        .await
        .unwrap();
    let request = synthetic_request();
    let tool = message_summary_submit_tool();
    let enabled = AtomicBool::new(true);
    let mut pending = std::pin::pin!(send_llm_structured_json_guarded(
        &config,
        None,
        &request,
        &tool,
        || enabled
            .load(Ordering::Acquire)
            .then_some(())
            .ok_or_else(gate_error),
    ));
    tokio::select! {
        biased;
        result = &mut pending => panic!("请求应等待 HTTP 名额: {result:?}"),
        () = std::future::ready(()) => {}
    }
    enabled.store(false, Ordering::Release);
    drop(permit);
    let result = pending.await;
    server.abort();
    assert_eq!(requests.load(Ordering::Relaxed), 0);
    assert_eq!(result, Err(gate_error()));
}

#[tokio::test]
async fn llm_dispatch_gate_stops_structured_fallback_and_can_resume() {
    let enabled = Arc::new(AtomicBool::new(true));
    let (config, requests, server) = loopback_model(Some(Arc::clone(&enabled))).await;
    let request = synthetic_request();
    let tool = message_summary_submit_tool();
    let gate = || {
        enabled
            .load(Ordering::Acquire)
            .then_some(())
            .ok_or_else(gate_error)
    };
    let result = send_llm_structured_json_guarded(&config, None, &request, &tool, gate).await;
    let first_count = requests.load(Ordering::Relaxed);
    enabled.store(true, Ordering::Release);
    let resumed = send_llm_structured_json_guarded(&config, None, &request, &tool, gate).await;
    server.abort();
    assert_eq!(first_count, 1);
    assert_eq!(result, Err(gate_error()));
    assert!(resumed.is_ok());
    assert_eq!(requests.load(Ordering::Relaxed), 2);
}
