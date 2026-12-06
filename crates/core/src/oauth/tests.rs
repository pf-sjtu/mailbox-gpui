use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

#[test]
fn builds_pkce_authorization_url_without_secret() {
    let request = build_oauth_authorization_url(OAuthProvider::Google, "client-id", 49152)
        .expect("authorization request builds");

    assert!(
        request
            .authorization_url
            .starts_with("https://accounts.google.com/")
    );
    assert!(request.authorization_url.contains("response_type=code"));
    assert!(
        request
            .authorization_url
            .contains("code_challenge_method=S256")
    );
    assert!(
        request
            .authorization_url
            .contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A49152%2Foauth%2Fcallback")
    );
    assert_eq!(
        request.redirect_url,
        "http://127.0.0.1:49152/oauth/callback"
    );
    assert!(!request.csrf_state.is_empty());
    assert!(!request.pkce_verifier.is_empty());
}

#[test]
fn builds_microsoft_authorization_url_with_imap_smtp_scopes_and_localhost_redirect() {
    let request = build_oauth_authorization_url(
        OAuthProvider::Microsoft,
        THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
        8765,
    )
    .expect("authorization request builds");

    // client_id 必须在 query 中且非空
    assert!(
        request.authorization_url.contains(&format!(
            "client_id={THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID}"
        )) || request.authorization_url.contains("client_id=9e5f94bc"),
        "authorize URL must embed client_id: {}",
        request.authorization_url
    );
    assert!(
        !request.authorization_url.contains("code_challenge"),
        "MS path no PKCE"
    );
    assert!(request.authorization_url.contains("offline_access"));
    assert!(request.authorization_url.contains("IMAP.AccessAsUser.All"));
    assert!(request.authorization_url.contains("SMTP.Send"));
    assert!(!request.authorization_url.contains("graph.microsoft.com"));
    // Thunderbird 公共客户端的 Azure 登记值是 https://localhost（无端口）。
    // 送 http://localhost:<port> 会被 AADSTS50011 redirect_uri mismatch 拒绝。
    assert_eq!(request.redirect_url, "https://localhost");
    assert!(
        request
            .authorization_url
            .contains("redirect_uri=https%3A%2F%2Flocalhost"),
        "authorize URL must embed https://localhost: {}",
        request.authorization_url
    );
    assert!(request.pkce_verifier.is_empty());
}

#[test]
fn token_form_body_always_contains_client_id_first() {
    let body = build_token_form_body(&[
        ("client_id", THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID),
        ("grant_type", "authorization_code"),
        ("code", "abc"),
        ("redirect_uri", "https://localhost"),
    ]);
    assert!(body.starts_with("client_id=9e5f94bc"));
    assert!(body.contains("grant_type=authorization_code"));
    assert!(!body.contains("code_verifier"));
    // Thunderbird 的 authorization_code 换 token 不带 scope
    assert!(!body.contains("scope="));
}

#[test]
fn microsoft_scopes_match_thunderbird_imap_smtp() {
    let scope = scope_string(OAuthProvider::Microsoft);
    assert!(scope.contains("IMAP.AccessAsUser.All"));
    assert!(scope.contains("SMTP.Send"));
    assert!(scope.contains("offline_access"));
    assert!(!scope.contains("graph.microsoft.com"));
    assert!(
        !scope.contains("openid"),
        "desktop TB IMAP path has no openid"
    );
}

#[test]
fn custom_microsoft_client_uses_http_loopback_with_port() {
    // 自建 Azure 应用：http loopback 允许任意端口，使用带端口回环地址。
    assert_eq!(
        oauth_redirect_url(OAuthProvider::Microsoft, "own-client-id", 8765),
        "http://localhost:8765"
    );
    assert_eq!(
        oauth_redirect_url(
            OAuthProvider::Microsoft,
            THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
            8765
        ),
        "https://localhost"
    );
}

#[test]
fn thunderbird_microsoft_client_id_is_stable_uuid() {
    assert_eq!(
        THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID,
        "9e5f94bc-e8a4-4e73-b8be-63364c29d753"
    );
}

#[test]
fn thunderbird_google_client_requests_offline_authorize_params() {
    let request = build_oauth_authorization_url(
        OAuthProvider::Google,
        THUNDERBIRD_GOOGLE_OAUTH_CLIENT_ID,
        8765,
    )
    .expect("google authorization request builds");
    assert!(request.authorization_url.contains("access_type=offline"));
    assert!(request.authorization_url.contains("prompt=consent"));
}

#[test]
fn xoauth2_response_uses_control_a_delimiters() {
    let response = xoauth2_initial_response("user@example.com", "token");

    assert_eq!(
        response,
        "user=user@example.com\x01auth=Bearer token\x01\x01"
    );
    assert_eq!(
        xoauth2_initial_response_base64("user@example.com", "token"),
        BASE64.encode(response)
    );
}

fn token_reply(status: u16, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut reply = format!(
        "HTTP/1.1 {status} Test\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    reply.extend_from_slice(body);
    reply
}

async fn drain_token_request(stream: &mut TcpStream) {
    let mut reader = BufReader::new(stream);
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
}

async fn token_request_with_replies(replies: Vec<Vec<u8>>) -> (AppResult<OAuthTokenSet>, usize) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/token", listener.local_addr().unwrap());
    let requests = std::sync::Arc::new(AtomicUsize::new(0));
    let observed = requests.clone();
    let server = tokio::spawn(async move {
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            observed.fetch_add(1, Ordering::Relaxed);
            drain_token_request(&mut socket).await;
            socket.write_all(&reply).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    let result = token_request(
        &url,
        &[
            ("client_id", "fake-client"),
            ("refresh_token", "fixture-secret"),
        ],
        Duration::from_secs(5),
    )
    .await;
    server.abort();
    (result, requests.load(Ordering::Relaxed))
}

const JSON_HEADER: &str = "Content-Type: application/json; charset=UTF-8\r\n";
const FIXTURE_SECRET: &str = "fixture-secret";

fn assert_redacted(error: &AppError) {
    assert!(!error.to_string().contains(FIXTURE_SECRET));
    assert!(
        !serde_json::to_string(error)
            .unwrap()
            .contains(FIXTURE_SECRET)
    );
}

#[tokio::test]
async fn token_request_exports_only_known_authoritative_rejection_codes() {
    for (status, provider_code, public_code) in [
        (400, "invalid_request", "OAUTH_INVALID_REQUEST"),
        (400, "invalid_grant", "OAUTH_INVALID_GRANT"),
        (400, "unauthorized_client", "OAUTH_UNAUTHORIZED_CLIENT"),
        (
            400,
            "unsupported_grant_type",
            "OAUTH_UNSUPPORTED_GRANT_TYPE",
        ),
        (400, "invalid_scope", "OAUTH_INVALID_SCOPE"),
        (400, "invalid_client", "OAUTH_INVALID_CLIENT"),
        (401, "invalid_client", "OAUTH_INVALID_CLIENT"),
    ] {
        let body =
            serde_json::json!({ "error": provider_code, "error_description": FIXTURE_SECRET });
        let (result, requests) = token_request_with_replies(vec![token_reply(
            status,
            JSON_HEADER,
            body.to_string().as_bytes(),
        )])
        .await;
        let error = result.expect_err("server refused token");
        assert_eq!(requests, 1);
        assert!(
            matches!(&error, AppError::Auth { code, retryable: false, .. } if code == public_code)
        );
        assert!(is_definitive_oauth_token_rejection(&error));
        assert_redacted(&error);
    }
}

#[tokio::test]
async fn token_request_keeps_untrusted_http_rejections_uncertain_and_redacted() {
    let error = br#"{"error":"invalid_grant","error_description":"fixture-secret"}"#;
    let contradictory =
        br#"{"error":"invalid_grant","access_token":null,"refresh_token":"fixture-secret"}"#;
    let null_token = br#"{"error":"invalid_grant","refresh_token":null}"#;
    for (status, headers, body) in [
        (200, JSON_HEADER, &error[..]),
        (401, JSON_HEADER, &error[..]),
        (429, JSON_HEADER, &error[..]),
        (503, JSON_HEADER, &error[..]),
        (400, "Content-Type: text/plain\r\n", &error[..]),
        (
            400,
            "Content-Type: application/json\r\nContent-Type: text/plain\r\n",
            &error[..],
        ),
        (400, "", &error[..]),
        (400, JSON_HEADER, &contradictory[..]),
        (400, JSON_HEADER, &null_token[..]),
        (
            400,
            JSON_HEADER,
            br#"{"error":"OAUTH_INVALID_GRANT","error_description":"fixture-secret"}"#,
        ),
    ] {
        let (actual, requests) =
            token_request_with_replies(vec![token_reply(status, headers, body)]).await;
        let actual = actual.expect_err("ambiguous result");
        assert_eq!(requests, 1);
        assert!(
            matches!(&actual, AppError::Network { code, .. } if code == "OAUTH_TOKEN_RESPONSE_UNCERTAIN")
        );
        assert!(!is_definitive_oauth_token_rejection(&actual));
        assert_redacted(&actual);
    }
}

#[tokio::test]
async fn token_request_rejects_malformed_and_invalid_utf8_without_exposing_body() {
    for body in [
        &b"malformed fixture-secret"[..],
        &b"{\"error\":\"invalid_grant\",\"error_description\":\"fixture-secret\xff\"}"[..],
        &br#"{"error":"invalid_client","error":"invalid_grant","error_description":"fixture-secret"}"#[..],
    ] {
        let (result, _) = token_request_with_replies(vec![token_reply(400, JSON_HEADER, body)]).await;
        let error = result.expect_err("invalid JSON");
        assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_JSON_INVALID"));
        assert_redacted(&error);
    }
}

#[tokio::test]
async fn token_request_keeps_truncated_and_timed_out_responses_uncertain() {
    let truncated = b"HTTP/1.1 400 Test\r\nContent-Type: application/json\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n{\"error\":\"invalid_grant\",\"error_description\":\"fixture-secret\"}";
    let (result, _) = token_request_with_replies(vec![truncated.to_vec()]).await;
    let error = result.expect_err("incomplete response");
    assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_BODY_FAILED"));
    assert!(!is_definitive_oauth_token_rejection(&error));
    assert_redacted(&error);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/token", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        drain_token_request(&mut socket).await;
        std::future::pending::<()>().await;
    });
    let result = token_request(
        &url,
        &[
            ("client_id", "fake-client"),
            ("refresh_token", FIXTURE_SECRET),
        ],
        Duration::from_millis(100),
    )
    .await;
    server.abort();
    let error = result.expect_err("request timed out");
    assert!(matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_HTTP_FAILED"));
    assert!(!is_definitive_oauth_token_rejection(&error));
    assert_redacted(&error);
}

#[tokio::test]
async fn token_request_does_not_forward_credentials_or_trust_a_redirect() {
    let (result, requests) = token_request_with_replies(vec![
        token_reply(307, "Location: /redirected\r\n", b""),
        token_reply(400, JSON_HEADER, br#"{"error":"invalid_grant"}"#),
    ])
    .await;
    let error = result.expect_err("redirect result stays unknown");
    assert_eq!(requests, 1);
    assert!(
        matches!(&error, AppError::Network { code, .. } if code == "OAUTH_TOKEN_RESPONSE_UNCERTAIN")
    );
    assert_redacted(&error);
}

#[tokio::test]
async fn token_request_preserves_success_fields_and_rejects_blank_access() {
    let (success, _) = token_request_with_replies(vec![token_reply(
        200, JSON_HEADER, br#"{"access_token":"fake-access","refresh_token":"fake-refresh","token_type":"Bearer","expires_in":3600,"scope":"example"}"#,
    )]).await;
    assert_eq!(
        success.unwrap(),
        OAuthTokenSet {
            access_token: "fake-access".to_owned(),
            refresh_token: Some("fake-refresh".to_owned()),
            token_type: Some("Bearer".to_owned()),
            expires_in: Some(3600),
            scope: Some("example".to_owned()),
        }
    );
    let (blank, _) = token_request_with_replies(vec![token_reply(
        200,
        JSON_HEADER,
        br#"{"access_token":"  ","refresh_token":"fixture-secret"}"#,
    )])
    .await;
    let error = blank.expect_err("blank access must not overwrite stored credentials");
    assert!(matches!(&error, AppError::Auth { code, .. } if code == "OAUTH_ACCESS_TOKEN_MISSING"));
    assert_redacted(&error);

    let (blank_refresh, _) = token_request_with_replies(vec![token_reply(
        200,
        JSON_HEADER,
        br#"{"access_token":"fake-access","refresh_token":" \t"}"#,
    )])
    .await;
    assert!(blank_refresh.unwrap().refresh_token.is_none());
}
