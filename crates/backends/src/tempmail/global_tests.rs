use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn fixture(
    steps: Vec<(&'static str, u16, serde_json::Value)>,
) -> (TempMailClient, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for (path, status, body) in steps {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0 && request.len() < 8192);
                request.extend_from_slice(&buffer[..n]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with(&format!("GET {path} HTTP/1.1\r\n")));
            assert!(
                request
                    .to_lowercase()
                    .contains("\r\nx-admin-auth: fixture-admin\r\n")
            );
            assert!(!request.to_lowercase().contains("authorization:"));
            let body = body.to_string();
            socket.write_all(format!("HTTP/1.1 {status} fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
    });
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    (
        TempMailClient::new(
            TempMailServiceConfig {
                worker_base_url: base,
            },
            http,
        ),
        task,
    )
}

fn mail(id: i64) -> serde_json::Value {
    serde_json::json!({"id":id,"address":"recipient@example.invalid","source":"sender@example.invalid","raw":"Subject: fixture\r\n\r\nbody","created_at":"2026-01-01"})
}

#[tokio::test]
async fn global_admin_page_and_detail_use_only_admin_get() {
    let (client, server) = fixture(vec![
        (
            "/admin/mails?limit=10&offset=20",
            200,
            serde_json::json!({"results":[mail(21)],"count":21}),
        ),
        ("/admin/mails/21", 200, mail(21)),
    ])
    .await;
    let page = client
        .admin_global_mails("fixture-admin", 10, 20)
        .await
        .unwrap();
    assert_eq!(page.results.len(), 1);
    assert_eq!(page.results[0].id, 21);
    assert_eq!(
        client
            .admin_global_mail_detail("fixture-admin", 21, 10, 20)
            .await
            .unwrap()
            .id,
        21
    );
    server.await.unwrap();
}

#[tokio::test]
async fn legacy_detail_falls_back_only_to_requested_page_and_same_id() {
    let (client, server) = fixture(vec![
        ("/admin/mails/21", 404, serde_json::json!({})),
        (
            "/admin/mails?limit=10&offset=20",
            200,
            serde_json::json!({"results":[mail(21)]}),
        ),
    ])
    .await;
    assert_eq!(
        client
            .admin_global_mail_detail("fixture-admin", 21, 10, 20)
            .await
            .unwrap()
            .id,
        21
    );
    server.await.unwrap();
}

#[tokio::test]
async fn global_admin_rejects_mismatched_detail_and_malformed_page() {
    let (client, server) = fixture(vec![
        ("/admin/mails/21", 200, mail(22)),
        (
            "/admin/mails?limit=10&offset=0",
            200,
            serde_json::json!({"results":[{"id":1}]}),
        ),
    ])
    .await;
    assert!(
        client
            .admin_global_mail_detail("fixture-admin", 21, 10, 0)
            .await
            .is_err()
    );
    assert!(
        client
            .admin_global_mails("fixture-admin", 10, 0)
            .await
            .is_err()
    );
    server.await.unwrap();
}

#[test]
fn global_client_rejects_unsafe_worker_origins() {
    for base in [
        "http://example.invalid",
        "https://user:password@example.invalid",
        "https://example.invalid/path",
        "https://example.invalid/?token=private",
        "https://example.invalid/#private",
    ] {
        assert!(TempMailClient::with_global_admin_base_url(base).is_err());
    }
    assert!(TempMailClient::with_global_admin_base_url("https://example.invalid").is_ok());
}

#[tokio::test]
async fn global_admin_auth_and_bad_json_never_echo_content() {
    let (client, server) = fixture(vec![(
        "/admin/mails?limit=10&offset=0",
        403,
        serde_json::json!({"secret":"private-body"}),
    )])
    .await;
    let error = client
        .admin_global_mails("fixture-admin", 10, 0)
        .await
        .unwrap_err();
    assert!(matches!(
        &error,
        AppError::Auth {
            retryable: false,
            ..
        }
    ));
    assert!(!error.to_string().contains("private-body"));
    assert!(!error.to_string().contains("fixture-admin"));
    server.await.unwrap();
}

#[tokio::test]
async fn global_admin_rejects_declared_over_budget_before_collecting_body() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 4096];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 67108865\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    let client = TempMailClient::new(
        TempMailServiceConfig {
            worker_base_url: format!("http://{address}"),
        },
        reqwest::Client::builder().no_proxy().build().unwrap(),
    );
    let error = client
        .admin_global_mails("fixture-admin", 10, 0)
        .await
        .unwrap_err();
    assert!(matches!(error,AppError::Validation{ref code,..}if code=="TEMPMAIL_GLOBAL_READ_LIMIT"));
    server.await.unwrap();
}
