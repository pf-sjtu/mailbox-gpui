use super::*;
use mailbox_core::AppError;

fn network(retryable: bool) -> AppError {
    AppError::Network {
        code: "IMAP_LIST_FAILED".into(),
        message: "fixture".into(),
        retryable,
    }
}

#[tokio::test]
async fn retryable_list_failure_uses_cached_scope_but_not_explicit_discovery() {
    assert!(matches!(
        discover_or_cached::<Vec<Folder>>(
            async { Err(network(true)) },
            Duration::from_secs(1),
            false,
            true,
            || Ok(())
        )
        .await
        .unwrap(),
        DiscoveryOutcome::Cached
    ));
    for (force, cached) in [(true, true), (false, false), (true, false)] {
        assert_eq!(
            discover_or_cached::<Vec<Folder>>(
                async { Err(network(true)) },
                Duration::from_secs(1),
                force,
                cached,
                || Ok(())
            )
            .await
            .err(),
            Some(network(true).to_string())
        );
    }
    for error in [
        network(false),
        AppError::Auth {
            code: "IMAP_XOAUTH2_FAILED".into(),
            message: "fixture".into(),
            retryable: true,
        },
        AppError::validation("IMAP_LIST_REJECTED", "fixture"),
    ] {
        let expected = error.to_string();
        assert_eq!(
            discover_or_cached::<Vec<Folder>>(
                async { Err(error) },
                Duration::from_secs(1),
                false,
                true,
                || Ok(())
            )
            .await
            .err(),
            Some(expected)
        );
    }
}

#[test]
fn cached_scope_is_exact_and_deferred_discovery_does_not_repeat_next_round() {
    let account = Uuid::new_v4();
    let mut folder = crate::tests::folder_for_test(account, "INBOX", SpecialUse::Inbox);
    folder.special_use = Some(SpecialUse::Inbox);
    assert!(cached_discovery_scope(&[folder.clone()], None, None, false));
    let mut unsubscribed = folder.clone();
    unsubscribed.subscribed = false;
    assert!(!cached_discovery_scope(
        &[unsubscribed.clone()],
        None,
        None,
        true
    ));
    assert!(cached_discovery_scope(
        &[unsubscribed],
        Some(folder.id),
        None,
        true
    ));
    assert!(cached_discovery_scope(
        &[folder.clone()],
        Some(folder.id),
        None,
        true
    ));
    assert!(!cached_discovery_scope(
        &[folder.clone()],
        Some(Uuid::new_v4()),
        None,
        false
    ));
    assert!(!cached_discovery_scope(
        &[folder.clone()],
        None,
        Some(&[folder.id, Uuid::new_v4()]),
        false
    ));
    assert!(!cached_discovery_scope(&[folder], None, Some(&[]), false));
    assert!(!discovery_required(false, false, true));
    assert!(discovery_required(true, false, true));
    assert!(discovery_required(false, true, true));
    assert!(discovery_required(false, false, false));
}

#[tokio::test]
async fn partial_loopback_list_timeout_discards_transport_before_cached_continuation() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let peer = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = BufReader::new(socket);
        let mut line = String::new();
        socket.read_line(&mut line).await.unwrap();
        assert_eq!(line, "A1 LIST \"\" \"*\"\r\n");
        socket.get_mut().write_all(b"* LIST (").await.unwrap();
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).await.unwrap();
    });
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let result = discover_or_cached::<Vec<Folder>>(
        async {
            stream.write_all(b"A1 LIST \"\" \"*\"\r\n").await.unwrap();
            stream.read_exact(&mut [0; 64]).await.unwrap();
            Ok(Vec::new())
        },
        Duration::from_millis(50),
        false,
        true,
        || Ok(()),
    )
    .await
    .unwrap();
    assert!(matches!(result, DiscoveryOutcome::Cached));
    assert!(!peer.is_finished());
    drop(stream);
    tokio::time::timeout(Duration::from_secs(1), peer)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn cancellation_or_lock_after_list_failure_never_reports_cached_success() {
    for reason in ["RUNTIME_CANCELLED", "APP_LOCKED: sync cancelled"] {
        let mut checks = 0;
        let result = discover_or_cached::<Vec<Folder>>(
            async { Err(network(true)) },
            Duration::from_secs(1),
            false,
            true,
            || {
                checks += 1;
                if checks == 2 {
                    Err(reason.to_owned())
                } else {
                    Ok(())
                }
            },
        )
        .await;
        assert_eq!(result.err(), Some(reason.to_owned()));
    }
    let account = Uuid::new_v4();
    let folder = crate::tests::folder_for_test(account, "INBOX", SpecialUse::Inbox);
    let result = discover_or_cached::<Vec<Folder>>(
        async { Ok(vec![folder.clone()]) },
        Duration::from_secs(1),
        true,
        false,
        || Ok(()),
    )
    .await
    .unwrap();
    assert!(matches!(result,DiscoveryOutcome::Fresh(folders)if folders==vec![folder]));
    for (force, cached) in [(true, true), (false, false)] {
        let result = discover_or_cached::<Vec<Folder>>(
            std::future::pending(),
            Duration::from_millis(1),
            force,
            cached,
            || Ok(()),
        )
        .await;
        assert_eq!(result.err(), Some("IMAP_LIST_TIMEOUT".to_owned()));
    }
}
