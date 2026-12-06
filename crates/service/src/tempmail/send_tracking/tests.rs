use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn respond_temp_send(
    socket: &mut tokio::net::TcpStream,
    counter: &AtomicUsize,
    accepting: &AtomicBool,
) {
    let mut data = [0u8; 8192];
    let _ = socket.read(&mut data).await.unwrap();
    counter.fetch_add(1, Ordering::SeqCst);
    if accepting.load(Ordering::SeqCst) {
        let body = r#"{"status":"ok","saved":true}"#;
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    }
    // 第一轮：服务端读到请求，但没有返回可确认的响应。
    socket.shutdown().await.unwrap();
}

#[tokio::test]
async fn ambiguous_http_response_blocks_new_uuid_after_database_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let calls = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let counter = calls.clone();
    let accept = Arc::new(AtomicBool::new(false));
    let accepting = accept.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            respond_temp_send(&mut socket, &counter, &accepting).await;
        }
    });
    let client =
        mailbox_backends::tempmail::TempMailClient::with_base_url(format!("http://{address}"))
            .unwrap();
    let payload = mailbox_backends::tempmail::TempMailSendRequest {
        from_name: None,
        to_name: None,
        to_mail: "receiver@example.test".into(),
        subject: "subject".into(),
        is_html: false,
        content: "body".into(),
    };
    for _ in 0..2 {
        let db = DbService::open_app(&paths).unwrap();
        let result = send_with_tracking(
            &db,
            "scope".into(),
            Uuid::new_v4().to_string(),
            "fingerprint".into(),
            false,
            || async {
                let error = client.send_mail("test-jwt", &payload).await.unwrap_err();
                (Err(error.to_string()), true)
            },
        )
        .await;
        assert!(result.is_err());
        db.shutdown();
    }
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "new UUID must not bypass the unresolved payload after reopen"
    );
    let db = DbService::open_app(&paths).unwrap();
    let check = check_tracked_send(
        &db,
        "scope".into(),
        Uuid::new_v4().to_string(),
        "fingerprint".into(),
    )
    .await
    .unwrap_err();
    assert!(check.contains("TEMPMAIL_VERIFICATION_REQUIRED"));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "pure checks must not send");
    accept.store(true, Ordering::SeqCst);
    let confirmed = Uuid::new_v4().to_string();
    send_with_tracking(
        &db,
        "scope".into(),
        confirmed.clone(),
        "fingerprint".into(),
        true,
        || {
            super::super::send_channels::send_channels(
                &client,
                "test-jwt",
                None,
                "from@example.test",
                &payload,
                String::new(),
            )
        },
    )
    .await
    .unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "explicit confirmation restores exactly one request"
    );
    send_with_tracking(
        &db,
        "scope".into(),
        confirmed,
        "fingerprint".into(),
        true,
        || async {
            panic!("accepted recovery must replay instead of sending");
        },
    )
    .await
    .unwrap();
    server.abort();
}

#[tokio::test]
async fn check_only_missing_or_rejected_never_claims_a_send() {
    let dir = tempfile::tempdir().unwrap();
    let db = DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let error = check_tracked_send(&db, "scope".into(), "missing".into(), "body".into())
        .await
        .unwrap_err();
    assert!(error.contains("TEMPMAIL_INTENT_NOT_FOUND"));
    assert_eq!(
        db.read(|store| store.temp_mail_send_state("scope", "missing", "body"))
            .await
            .unwrap(),
        TempMailSendClaim::NotFound
    );
    db.write(|store| {
        store.claim_temp_mail_send("scope", "rejected", "body")?;
        store.finish_temp_mail_send("scope", "rejected", "rejected", None)
    })
    .await
    .unwrap();
    let error = check_tracked_send(&db, "scope".into(), "rejected".into(), "body".into())
        .await
        .unwrap_err();
    assert!(error.contains("TEMPMAIL_INTENT_REJECTED"));
    assert_eq!(
        db.read(|store| store.temp_mail_send_state("scope", "rejected", "body"))
            .await
            .unwrap(),
        TempMailSendClaim::Rejected
    );
}

#[tokio::test]
async fn preparation_failure_is_definite_and_retries_without_quarantine() {
    let dir = tempfile::tempdir().unwrap();
    let db = DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let error = send_with_tracking(
        &db,
        "scope".into(),
        "intent".into(),
        "body".into(),
        false,
        || async {
            (
                Err("TEMPMAIL_PREPARE_TIMEOUT: no send endpoint called".into()),
                false,
            )
        },
    )
    .await
    .unwrap_err();
    assert!(!error.contains("TEMPMAIL_OUTCOME_UNKNOWN"));
    send_with_tracking(
        &db,
        "scope".into(),
        "intent".into(),
        "body".into(),
        false,
        || async {
            (
                Ok(TempMailSendResultDto {
                    status: "ok".into(),
                    saved: None,
                    message: None,
                }),
                false,
            )
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn accepted_replay_does_not_call_network_but_new_intent_can_send() {
    let dir = tempfile::tempdir().unwrap();
    let db = DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let calls = AtomicUsize::new(0);
    for intent in ["one", "one", "two"] {
        send_with_tracking(
            &db,
            "scope".into(),
            intent.into(),
            "fingerprint".into(),
            false,
            || async {
                calls.fetch_add(1, Ordering::SeqCst);
                (
                    Ok(TempMailSendResultDto {
                        status: "ok".into(),
                        saved: Some(true),
                        message: None,
                    }),
                    false,
                )
            },
        )
        .await
        .unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

async fn fallback_case(admin_body: &'static str, expected_ok: bool) {
    use axum::{Router, http::StatusCode, routing::post};
    let dir = tempfile::tempdir().unwrap();
    let db = DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let user_calls = Arc::new(AtomicUsize::new(0));
    let admin_calls = Arc::new(AtomicUsize::new(0));
    let users = user_calls.clone();
    let admins = admin_calls.clone();
    let router = Router::new()
        .route(
            "/api/send_mail",
            post(move || {
                let calls = users.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::BAD_REQUEST, "No balance")
                }
            }),
        )
        .route(
            "/admin/send_mail",
            post(move || {
                let calls = admins.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    admin_body
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client =
        mailbox_backends::tempmail::TempMailClient::with_base_url(format!("http://{address}"))
            .unwrap();
    let payload = mailbox_backends::tempmail::TempMailSendRequest {
        from_name: None,
        to_name: None,
        to_mail: "to@example.test".into(),
        subject: "subject".into(),
        is_html: false,
        content: "body".into(),
    };
    for _ in 0..2 {
        let outcome = send_with_tracking(
            &db,
            "scope".into(),
            "intent".into(),
            "fingerprint".into(),
            false,
            || {
                super::super::send_channels::send_channels(
                    &client,
                    "test-jwt",
                    Some("test-admin"),
                    "from@example.test",
                    &payload,
                    String::new(),
                )
            },
        )
        .await;
        assert_eq!(outcome.is_ok(), expected_ok);
    }
    assert_eq!(user_calls.load(Ordering::SeqCst), 1);
    assert_eq!(admin_calls.load(Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn explicit_balance_rejection_keeps_admin_fallback_and_replays_acceptance() {
    fallback_case(r#"{"status":"ok","saved":true}"#, true).await;
}

#[tokio::test]
async fn admin_missing_confirmation_is_quarantined_without_second_fallback() {
    fallback_case("{}", false).await;
}

#[test]
fn intent_identity_is_shared_across_local_ids_and_bound_to_payload() {
    let payload = mailbox_backends::tempmail::TempMailSendRequest {
        from_name: None,
        to_name: None,
        to_mail: "to@example.test".into(),
        subject: "s".into(),
        is_html: false,
        content: "b".into(),
    };
    let token = Uuid::new_v4().to_string();
    let first = send_keys(
        "https://worker.example/",
        "From@example.test",
        Some(&token),
        &payload,
    )
    .unwrap();
    let second = send_keys(
        "https://worker.example",
        "from@example.test",
        Some(&token),
        &payload,
    )
    .unwrap();
    assert_eq!(first, second);
    let mut changed = payload;
    changed.content = "edited".into();
    let third = send_keys(
        "https://worker.example",
        "from@example.test",
        Some(&token),
        &changed,
    )
    .unwrap();
    assert_eq!(first.0, third.0);
    assert_eq!(first.1, third.1);
    assert_ne!(first.2, third.2);
}
