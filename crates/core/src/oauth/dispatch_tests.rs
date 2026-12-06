use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpSocket, TcpStream},
};

const FORM: &[(&str, &str)] = &[
    ("client_id", "synthetic-client"),
    ("refresh_token", "fixture-private"),
];

fn assert_redacted(error: &AppError) {
    assert!(!error.to_string().contains("fixture-private"));
    assert!(
        !serde_json::to_string(error)
            .unwrap()
            .contains("fixture-private")
    );
}

#[tokio::test]
async fn refused_connect_is_provably_not_sent() {
    let reserved = TcpSocket::new_v4().unwrap();
    reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let url = format!("http://{}/token", reserved.local_addr().unwrap());
    // Windows 的闭端口连接拒绝可能晚于 2s；等待明确连接器拒绝，不能拿总超时当未发送。
    let error = token_request(&url, FORM, Duration::from_secs(10))
        .await
        .expect_err("connection refused");
    assert!(oauth_request_was_not_sent(&error));
    assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_CONNECT_FAILED"));
    assert_redacted(&error);
}

#[tokio::test]
async fn request_builder_failure_is_provably_not_sent() {
    let error = token_request(
        "://invalid-url-fixture-private",
        FORM,
        Duration::from_secs(2),
    )
    .await
    .expect_err("invalid URL cannot dispatch");
    assert!(oauth_request_was_not_sent(&error));
    assert!(
        matches!(&error, AppError::Network { code, .. } if code == "OAUTH_REQUEST_BUILD_FAILED")
    );
    assert_redacted(&error);
}

async fn receive_post(socket: &mut TcpStream) {
    let mut reader = BufReader::new(socket);
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.unwrap();
    assert!(String::from_utf8(body).unwrap().contains("fixture-private"));
}

async fn accepted_then_stalled(body_started: bool) -> (AppError, usize) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/token", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let received = requests.clone();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        receive_post(&mut socket).await;
        received.fetch_add(1, Ordering::SeqCst);
        if body_started {
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{\"access_token\":\"partial").await.unwrap();
        }
        std::future::pending::<()>().await;
    });
    let error = token_request(&url, FORM, Duration::from_millis(250))
        .await
        .expect_err("stalled response");
    let count = requests.load(Ordering::SeqCst);
    server.abort();
    (error, count)
}

#[tokio::test]
async fn accepted_post_header_timeout_stays_unknown() {
    let (error, count) = accepted_then_stalled(false).await;
    assert_eq!(count, 1);
    assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_HTTP_FAILED"));
    assert!(!oauth_request_was_not_sent(&error));
    assert_redacted(&error);
}

#[tokio::test]
async fn accepted_post_body_timeout_stays_unknown() {
    let (error, count) = accepted_then_stalled(true).await;
    assert_eq!(count, 1);
    assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_BODY_FAILED"));
    assert!(!oauth_request_was_not_sent(&error));
    assert_redacted(&error);
}

#[test]
fn classification_uses_typed_codes_and_not_messages() {
    let forged_text = super::oauth_network_error("OAUTH_TOKEN_HTTP_FAILED", "OAUTH_CONNECT_FAILED");
    assert!(!oauth_request_was_not_sent(&forged_text));
    let wrong_kind = AppError::Auth {
        code: "OAUTH_CONNECT_FAILED".into(),
        message: String::new(),
        retryable: false,
    };
    assert!(!oauth_request_was_not_sent(&wrong_kind));
    let builder = super::oauth_network_error(
        "OAUTH_CLIENT_BUILD_FAILED",
        "synthetic client initialization failure",
    );
    assert!(oauth_request_was_not_sent(&builder));
}

#[tokio::test]
async fn accepted_post_disconnect_is_not_retried_or_classified_as_unsent() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/token", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let observed = requests.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            receive_post(&mut socket).await;
            observed.fetch_add(1, Ordering::SeqCst);
            drop(socket); // 已接受完整 POST，但未给响应；监听仍在，可观测任何错误重发。
        }
    });
    let error = token_request(&url, FORM, Duration::from_secs(2))
        .await
        .expect_err("accepted request disconnected");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert!(!oauth_request_was_not_sent(&error));
    assert_redacted(&error);
    server.abort();
}

#[tokio::test]
async fn truncated_token_body_is_not_classified_as_unsent() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/token", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        receive_post(&mut socket).await;
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n{\"access_token\":\"fixture-private").await.unwrap();
    });
    let error = token_request(&url, FORM, Duration::from_secs(2))
        .await
        .expect_err("truncated response");
    server.await.unwrap();
    assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_BODY_FAILED"));
    assert!(!oauth_request_was_not_sent(&error));
    assert_redacted(&error);
}
