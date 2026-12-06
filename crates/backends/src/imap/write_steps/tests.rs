mod folder_count;

use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};

#[derive(Clone, Copy)]
enum Failure {
    Disconnect,
    Reject,
    Gone,
}

#[tokio::test]
async fn empty_folder_uses_server_uid_range_and_stops_after_store_rejection() {
    for (uidplus, reject, expected_count) in [
        (true, false, 3),
        (false, false, 3),
        (true, true, 3),
        (true, false, 2),
    ] {
        let (client, server) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut wire = BufReader::new(server);
            let mut commands = Vec::new();
            loop {
                let mut line = String::new();
                if wire.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                commands.push(command.to_owned());
                let reply = match command {
                    "UID SEARCH ALL" => format!("* SEARCH 4 37 859\r\n{tag} OK searched\r\n"),
                    command if reject && command.starts_with("UID STORE ") => {
                        format!("{tag} NO permission denied\r\n")
                    }
                    _ => format!("{tag} OK completed\r\n"),
                };
                wire.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
            commands
        });
        let mut session = async_imap::Client::new(client)
            .login("fixture", "fixture")
            .await
            .unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            empty_steps(&mut session, uidplus, expected_count),
        )
        .await
        .unwrap();
        drop(session);
        let commands = server.await.unwrap();
        if expected_count == 2 {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("EMPTY_FOLDER_COUNT_CHANGED")
            );
            assert_eq!(commands.len(), 2);
            assert_eq!(commands[1], "UID SEARCH ALL");
            continue;
        }
        assert_eq!(
            &commands[1..3],
            [
                "UID SEARCH ALL",
                r"UID STORE 1:859 +FLAGS.SILENT (\Deleted)"
            ]
        );
        if reject {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("permission denied")
            );
            assert_eq!(commands.len(), 3);
        } else {
            result.unwrap();
            assert_eq!(
                commands[3],
                if uidplus {
                    "UID EXPUNGE 1:859"
                } else {
                    "EXPUNGE"
                }
            );
        }
    }
}

#[tokio::test]
async fn empty_folder_reports_store_success_when_expunge_is_rejected_or_lost() {
    for completion in [Some("NO"), Some("BAD"), None] {
        let (client, server) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut wire = BufReader::new(server);
            loop {
                let mut line = String::new();
                if wire.read_line(&mut line).await.unwrap() == 0 {
                    return;
                }
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                let reply = match command {
                    "UID SEARCH ALL" => format!("* SEARCH 4\r\n{tag} OK found\r\n"),
                    "UID EXPUNGE 1:4" => {
                        if let Some(status) = completion {
                            wire.get_mut()
                                .write_all(
                                    format!("{tag} {status} fixture expunge blocked\r\n")
                                        .as_bytes(),
                                )
                                .await
                                .unwrap();
                        }
                        return;
                    }
                    _ => format!("{tag} OK success\r\n"),
                };
                wire.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut session = async_imap::Client::new(client)
            .login("fixture", "fixture")
            .await
            .unwrap();
        let error =
            tokio::time::timeout(Duration::from_secs(2), empty_steps(&mut session, true, 1))
                .await
                .unwrap()
                .unwrap_err();
        assert!(
            matches!(error, AppError::Network { code, retryable: false, .. } if code == IMAP_EMPTY_MARKED_DELETED)
        );
        server.await.unwrap();
    }
}

async fn serve(
    mut wire: BufReader<DuplexStream>,
    stage: &'static str,
    failure: Failure,
    copies: Arc<AtomicUsize>,
) {
    loop {
        let mut line = String::new();
        if wire.read_line(&mut line).await.unwrap() == 0 {
            return;
        }
        let (tag, command) = line.trim_end().split_once(' ').unwrap();
        if command.starts_with("APPEND ") {
            let length = command
                .rsplit_once('{')
                .unwrap()
                .1
                .trim_end_matches('}')
                .parse::<usize>()
                .unwrap();
            wire.get_mut().write_all(b"+ Ready\r\n").await.unwrap();
            let mut literal = vec![0; length + 2];
            wire.read_exact(&mut literal).await.unwrap();
        }
        if command.starts_with(stage) {
            match failure {
                Failure::Disconnect => {
                    if matches!(stage, "UID COPY" | "UID MOVE" | "APPEND") {
                        copies.fetch_add(1, Ordering::SeqCst);
                    }
                    return;
                }
                Failure::Reject | Failure::Gone => {
                    let reason = if matches!(failure, Failure::Gone) {
                        "[NONEXISTENT] no such message"
                    } else {
                        "rejected"
                    };
                    wire.get_mut()
                        .write_all(format!("{tag} NO {reason}\r\n").as_bytes())
                        .await
                        .unwrap();
                    continue;
                }
            }
        }
        if command.starts_with("UID COPY") {
            copies.fetch_add(1, Ordering::SeqCst);
        }
        if command.starts_with("UID EXPUNGE") {
            wire.get_mut().write_all(b"* 1 EXPUNGE\r\n").await.unwrap();
        }
        wire.get_mut()
            .write_all(format!("{tag} OK completed\r\n").as_bytes())
            .await
            .unwrap();
    }
}

async fn write_outcome(
    stage: &'static str,
    failure: Failure,
    method: Option<ImapMoveMethod>,
) -> (AppResult<()>, usize) {
    let (client, server) = tokio::io::duplex(4096);
    let copies = Arc::new(AtomicUsize::new(0));
    let task = tokio::spawn(serve(
        BufReader::new(server),
        stage,
        failure,
        copies.clone(),
    ));
    let mut session = async_imap::Client::new(client)
        .login("synthetic", "synthetic")
        .await
        .unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(2), async {
        match method {
            Some(method) => move_steps(&mut session, method, "7", "Target").await,
            None if stage == "APPEND" => {
                append_step(&mut session, "Drafts", b"Subject: synthetic\r\n\r\nbody").await
            }
            None => copy_step(&mut session, "7", "Target").await,
        }
    })
    .await
    .expect("local protocol step must finish");
    drop(session);
    task.await.unwrap();
    (outcome, copies.load(Ordering::SeqCst))
}

async fn write_failure(
    stage: &'static str,
    failure: Failure,
    method: Option<ImapMoveMethod>,
) -> (AppError, usize) {
    let (outcome, copies) = write_outcome(stage, failure, method).await;
    (outcome.expect_err(stage), copies)
}

fn assert_unknown(error: &AppError) {
    assert!(
        matches!(error, AppError::Network { code, retryable: false, .. } if code == "IMAP_WRITE_OUTCOME_UNKNOWN"),
        "a possibly completed write must be isolated, got {error:?}"
    );
}

#[tokio::test]
async fn copy_lost_completion_is_unknown() {
    let (error, copies) = write_failure("UID COPY", Failure::Disconnect, None).await;
    assert_eq!(copies, 1);
    assert_unknown(&error);
}

#[tokio::test]
async fn append_lost_completion_is_unknown() {
    let (error, copies) = write_failure("APPEND", Failure::Disconnect, None).await;
    assert_eq!(copies, 1);
    assert_unknown(&error);
}

#[tokio::test]
async fn tagged_rejection_before_side_effect_is_not_unknown() {
    for stage in ["UID COPY", "APPEND"] {
        let (error, copies) = write_failure(stage, Failure::Reject, None).await;
        assert_eq!(copies, 0);
        assert!(!error.to_string().contains("IMAP_WRITE_OUTCOME_UNKNOWN"));
    }
}

#[tokio::test]
async fn move_rejected_before_copy_does_not_enter_unknown_state() {
    for (stage, method) in [
        ("UID MOVE", ImapMoveMethod::UidMove),
        ("UID COPY", ImapMoveMethod::CopyUidExpunge),
    ] {
        let (error, copies) = write_failure(stage, Failure::Reject, Some(method)).await;
        assert_eq!(copies, 0);
        assert!(!error.to_string().contains("IMAP_WRITE_OUTCOME_UNKNOWN"));
    }
}

#[tokio::test]
async fn native_move_lost_completion_is_unknown() {
    let (error, copies) = write_failure(
        "UID MOVE",
        Failure::Disconnect,
        Some(ImapMoveMethod::UidMove),
    )
    .await;
    assert_eq!(copies, 1);
    assert_unknown(&error);
}

#[tokio::test]
async fn fallback_move_never_repeats_copy_after_delete_phase_failure() {
    for stage in ["UID STORE", "UID EXPUNGE"] {
        for failure in [Failure::Reject, Failure::Disconnect] {
            let (error, copies) =
                write_failure(stage, failure, Some(ImapMoveMethod::CopyUidExpunge)).await;
            assert_eq!(copies, 1);
            assert_unknown(&error);
        }
    }
}

#[tokio::test]
async fn fallback_move_checks_successful_completion_with_untagged_responses() {
    let (outcome, copies) = write_outcome(
        "NO FAILURE",
        Failure::Reject,
        Some(ImapMoveMethod::CopyUidExpunge),
    )
    .await;
    outcome.expect("tagged OK after untagged EXPUNGE completes the move");
    assert_eq!(copies, 1);
}

async fn idempotent_outcome(stage: &'static str, failure: Failure, delete: bool) -> AppResult<()> {
    let (client, server) = tokio::io::duplex(4096);
    let task = tokio::spawn(serve(
        BufReader::new(server),
        stage,
        failure,
        Arc::new(AtomicUsize::new(0)),
    ));
    let mut session = async_imap::Client::new(client)
        .login("synthetic", "synthetic")
        .await
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), async {
        if delete {
            delete_steps(&mut session, "7").await
        } else {
            flag_step(&mut session, "7", "+FLAGS.SILENT (\\Seen)")
                .await
                .map_err(imap_command_error)
        }
    })
    .await
    .expect("idempotent command must finish");
    drop(session);
    task.await.unwrap();
    result
}

#[tokio::test]
async fn idempotent_flag_store_rejection_is_not_success() {
    assert!(
        idempotent_outcome("UID STORE", Failure::Reject, false)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn idempotent_delete_store_rejection_is_not_success() {
    assert!(
        idempotent_outcome("UID STORE", Failure::Reject, true)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn idempotent_delete_expunge_rejection_is_not_success() {
    assert!(
        idempotent_outcome("UID EXPUNGE", Failure::Reject, true)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn idempotent_delete_already_gone_stays_successful() {
    for stage in ["UID STORE", "UID EXPUNGE"] {
        idempotent_outcome(stage, Failure::Gone, true)
            .await
            .unwrap();
    }
}
