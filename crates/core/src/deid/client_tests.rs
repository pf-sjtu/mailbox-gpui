#[cfg(test)]
mod tests {
    use super::super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    pub(crate) fn code_of(error: &AppError) -> String {
        match error {
            AppError::Network { code, .. }
            | AppError::Auth { code, .. }
            | AppError::Validation { code, .. }
            | AppError::Storage { code, .. }
            | AppError::NotFound { code, .. }
            | AppError::Internal { code, .. } => code.clone(),
        }
    }

    // ---------- 最小假 HTTP 服务（裸 TcpListener，无新 dev-dep） ----------

    type Handler = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

    fn http_response(status: u16, body: &str) -> String {
        let reason = match status {
            200 => "OK",
            401 => "Unauthorized",
            413 => "Content Too Large",
            _ => "Error",
        };
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    /// 启动假服务；handler 返回 None 表示挂起不响应（用于超时测试）。
    /// 返回 `http://127.0.0.1:port` base URL；请求头+体被捕获供断言。
    async fn spawn_fake_server(handler: Handler, captured: Arc<Mutex<Vec<String>>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let handler = handler.clone();
                let captured = captured.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head_end = loop {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                                    break pos + 4;
                                }
                            }
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let content_length = head
                        .lines()
                        .filter_map(|line| line.split_once(':'))
                        .find(|(key, _)| key.trim().eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + content_length {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let body = String::from_utf8_lossy(&buf[head_end..head_end + content_length])
                        .to_string();
                    captured
                        .lock()
                        .expect("captured lock")
                        .push(format!("{head}\n{body}"));
                    let Some(response) = handler(&body) else {
                        // 永不响应，socket 保活以触发客户端超时。
                        std::future::pending::<()>().await;
                        unreachable!()
                    };
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn non_loopback_base_url_rejected() {
        for bad in [
            "http://192.168.1.10:8765",
            "https://deid.example.com",
            "ftp://127.0.0.1:21",
            "http://0.0.0.0:8765",
            "not a url",
        ] {
            let error =
                DeidClient::new(bad, Duration::from_secs(1), None).expect_err("must reject");
            assert_eq!(code_of(&error), "DEID_BASE_URL_NOT_LOOPBACK", "{bad}");
        }
        for good in [
            "http://127.0.0.1:8765",
            "http://localhost:8765",
            "https://LOCALHOST:8765",
            "http://[::1]:8765",
            "http://127.0.0.2:1",
        ] {
            DeidClient::new(good, Duration::from_secs(1), None)
                .unwrap_or_else(|error| panic!("{good} should be accepted: {error}"));
        }
    }

    #[tokio::test]
    async fn detect_parses_entities_and_sends_bearer() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let body = concat!(
            r#"{"entities":["#,
            r#"{"start":4,"end":15,"kind":"PHONE","text":"13800138000","score":1.0,"detector":"rule"},"#,
            // 服务端 split 字段是全文绝对偏移：EMAIL local_end=1（'@' 位于 abs 1），
            // URL host_end=28（span start 16 + "https://h.com" 前缀长 12）。
            r#"{"start":0,"end":7,"kind":"EMAIL","text":"a@B.com","score":1.0,"detector":"rule","local_end":1},"#,
            r#"{"start":16,"end":31,"kind":"URL","text":"https://h.com/p","score":1.0,"detector":"rule","host_end":28}]"#,
            r#", "protocol_version":"1.0","model_version":"m1","policy_version":"p1","npu_active":true,"latency_ms":7}"#
        );
        let base = spawn_fake_server(
            Arc::new(move |_| Some(http_response(200, body))),
            captured.clone(),
        )
        .await;
        let client =
            DeidClient::new(&base, Duration::from_secs(2), Some("tok".to_owned())).expect("client");
        let response = client
            .detect("请联系", &["PHONE".to_owned()], Some(0.5))
            .await
            .expect("detect ok");
        assert_eq!(response.protocol_version, "1.0");
        assert_eq!(response.model_version.as_deref(), Some("m1"));
        assert_eq!(response.entities.len(), 3);
        assert_eq!(response.entities[1].split, 1, "EMAIL local_end → split");
        assert_eq!(response.entities[2].split, 12, "URL host_end → split");
        assert_eq!(response.entities[0].split, 0);
        let raw = captured.lock().expect("lock")[0].clone();
        let sent = raw.to_ascii_lowercase();
        assert!(sent.contains("authorization: bearer tok"), "{raw}");
        assert!(raw.contains("\"categories\":[\"PHONE\"]"), "{raw}");
        assert!(raw.contains("\"min_score\":0.5"), "{raw}");
    }

    #[tokio::test]
    async fn detect_without_token_sends_no_authorization() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let body = r#"{"entities":[],"protocol_version":1}"#;
        let base = spawn_fake_server(
            Arc::new(move |_| Some(http_response(200, body))),
            captured.clone(),
        )
        .await;
        let client = DeidClient::new(&base, Duration::from_secs(2), None).expect("client");
        let response = client.detect("x", &[], None).await.expect("detect ok");
        assert_eq!(
            response.protocol_version, "1",
            "数字形态 protocol_version 也接受"
        );
        let sent = captured.lock().expect("lock")[0].to_ascii_lowercase();
        assert!(!sent.contains("authorization"), "{sent}");
    }

    #[tokio::test]
    async fn detect_401_maps_to_auth_error() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_fake_server(
            Arc::new(|_| Some(http_response(401, r#"{"code":"DEID_UNAUTHORIZED"}"#))),
            captured,
        )
        .await;
        let client =
            DeidClient::new(&base, Duration::from_secs(2), Some("bad".to_owned())).expect("client");
        let error = client.detect("x", &[], None).await.expect_err("401");
        assert_eq!(code_of(&error), "DEID_UNAUTHORIZED");
        assert!(!error.is_retryable());
    }

    #[tokio::test]
    async fn protocol_major_mismatch_rejected() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_fake_server(
            Arc::new(|_| {
                Some(http_response(
                    200,
                    r#"{"entities":[],"protocol_version":"2.0"}"#,
                ))
            }),
            captured,
        )
        .await;
        let client = DeidClient::new(&base, Duration::from_secs(2), None).expect("client");
        let error = client.detect("x", &[], None).await.expect_err("mismatch");
        assert_eq!(code_of(&error), "DEID_PROTOCOL_MISMATCH");
    }

    #[tokio::test]
    async fn request_timeout_maps_to_unavailable() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_fake_server(Arc::new(|_| None), captured).await;
        let client = DeidClient::new(&base, Duration::from_millis(200), None).expect("client");
        let error = client.health().await.expect_err("timeout");
        assert_eq!(code_of(&error), "DEID_UNAVAILABLE");
        assert!(error.is_retryable());
    }

    #[tokio::test]
    async fn health_parses_optional_fields() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_fake_server(
            Arc::new(|_| {
                Some(http_response(
                    200,
                    r#"{"status":"ok","protocol_version":"1.0","model_version":"m9","policy_version":"p9","npu_active":true,"degraded":false,"rules_version":"r3"}"#,
                ))
            }),
            captured,
        )
        .await;
        let client = DeidClient::new(&base, Duration::from_secs(2), None).expect("client");
        let health = client.health().await.expect("health ok");
        assert_eq!(health.npu_active, Some(true));
        assert_eq!(health.degraded, Some(false));
        assert_eq!(health.policy_version.as_deref(), Some("p9"));
    }

    /// detect 超时按输入规模放宽：小输入用配置值，大输入按 2k 字符/秒底线
    /// 缩放且封顶 10min（超大文本不再被默认 10s 超时误杀为 UNAVAILABLE）。
    #[test]
    fn detect_timeout_scales_with_input_size() {
        let base = Duration::from_secs(10);
        assert_eq!(super::super::client::detect_timeout(base, 1_000), base);
        assert_eq!(super::super::client::detect_timeout(base, 20_000), base);
        assert_eq!(
            super::super::client::detect_timeout(base, 100_000),
            Duration::from_secs(80)
        );
        assert_eq!(
            super::super::client::detect_timeout(Duration::from_mins(2), 200_000),
            Duration::from_secs(130)
        );
        assert_eq!(
            super::super::client::detect_timeout(base, usize::MAX),
            Duration::from_mins(10)
        );
    }

    /// 413 输入过大映射为不可重试校验错误而非 `DEID_UNAVAILABLE`：
    /// 防止把「输入超界」误当服务故障反复重试。
    #[tokio::test]
    async fn input_too_large_maps_to_validation_not_unavailable() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_fake_server(
            Arc::new(|_| Some(http_response(413, r#"{"code":"DEID_INPUT_TOO_LARGE"}"#))),
            captured,
        )
        .await;
        let client = DeidClient::new(&base, Duration::from_secs(2), None).expect("client");
        let error = client.detect("x", &[], None).await.expect_err("413");
        assert!(matches!(
            error,
            AppError::Validation { ref code, .. } if code == "DEID_INPUT_TOO_LARGE"
        ));
        assert!(!error.is_retryable());
    }
}
