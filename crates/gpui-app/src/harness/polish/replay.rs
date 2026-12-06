use super::fixtures;
use crate::views::Shell;
use mailbox_core::{AppPaths, OutboxOperationKind};
use mailbox_service::{platform::AppEvent, ui_harness::MailboxStore};

const REJECTION: &str = "NO fixture permission denied";

pub(in crate::harness) fn settle_fixture_moves(
    shell: &Shell,
    show_unknown: bool,
) -> Option<Vec<AppEvent>> {
    let messages = [fixtures::MARKETING, fixtures::PLAIN_MAIL, fixtures::REMOTE];
    if shell
        .state
        .messages
        .iter()
        .any(|mail| messages.iter().any(|id| mail.message_id == id.to_string()))
    {
        return None;
    }
    let paths = AppPaths::default_paths().ok()?;
    let store = MailboxStore::open_app_database(&paths).ok()?;
    if messages.into_iter().any(|id| {
        !store
            .message_envelope(id)
            .is_ok_and(|mail| mail.folder_id == fixtures::SERVER_DROP)
    }) {
        return None;
    }
    let operations = store.list_pending_outbox_operations(10).ok()?;
    let mut events = Vec::new();
    for (message, expected) in [
        (fixtures::MARKETING, fixtures::INBOX),
        (fixtures::PLAIN_MAIL, fixtures::SERVER_DROP),
        (fixtures::REMOTE, fixtures::SERVER_DROP),
    ] {
        let operation = operations.iter().find(|op| {
            op.kind == OutboxOperationKind::Move
                && serde_json::from_str::<serde_json::Value>(&op.payload_json)
                    .is_ok_and(|payload| payload["message_id"] == message.to_string())
        })?;
        if !store
            .claim_due_outbox_operation(operation.id, "ui-fixture", i64::MAX)
            .ok()?
        {
            return None;
        }
        match message {
            fixtures::MARKETING => store.mark_outbox_operation_failed(
                operation.id,
                r#"{"code":"IMAP_MOVE_REJECTED","message":"NO fixture permission denied"}"#,
            ),
            fixtures::PLAIN_MAIL => store.mark_outbox_operation_succeeded(operation.id),
            _ => store.require_outbox_operation_remote_verification(
                operation.id,
                r#"{"code":"IMAP_WRITE_OUTCOME_UNKNOWN"}"#,
            ),
        }
        .ok()?;
        if store.message_envelope(message).ok()?.folder_id != expected {
            return None;
        }
        if matches!(message, fixtures::MARKETING | fixtures::PLAIN_MAIL) || show_unknown {
            events.push(AppEvent::MessageMoveResolved {
                operation_id: operation.id,
                confirmed: message == fixtures::PLAIN_MAIL,
                rejection: (message == fixtures::MARKETING).then(|| REJECTION.to_owned()),
            });
        }
    }
    Some(events)
}

pub(in crate::harness) fn move_result_is_visible(shell: &Shell, show_unknown: bool) -> bool {
    shell
        .state
        .messages
        .iter()
        .any(|mail| mail.message_id == fixtures::MARKETING.to_string())
        && !shell.state.messages.iter().any(|mail| {
            mail.message_id == fixtures::PLAIN_MAIL.to_string()
                || mail.message_id == fixtures::REMOTE.to_string()
        })
        && shell.harness_move_counts()
            == [(usize::from(!show_unknown), 1, 1, usize::from(show_unknown))]
}

pub(in crate::harness) fn move_fixture_diagnostic(shell: &Shell) -> String {
    let ids = [fixtures::MARKETING, fixtures::PLAIN_MAIL, fixtures::REMOTE];
    let stored = AppPaths::default_paths().ok().and_then(|paths| {
        let store = MailboxStore::open_app_database(&paths).ok()?;
        let folders = ids.map(|id| store.message_envelope(id).ok().map(|mail| mail.folder_id));
        Some((
            folders,
            store.list_due_outbox_operations(i64::MAX, 10).ok()?.len(),
        ))
    });
    let present = ids.map(|id| {
        shell
            .state
            .messages
            .iter()
            .any(|mail| mail.message_id == id.to_string())
    });
    format!(
        "stored={stored:?}, present={present:?}, feedback={:?}",
        shell.harness_move_counts()
    )
}
