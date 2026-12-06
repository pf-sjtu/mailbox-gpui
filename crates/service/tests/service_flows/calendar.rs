use super::{account, isolated_profile, request};
use mailbox_core::ProtocolKind;
use mailbox_service::calendar;
use mailbox_storage::MailboxStore;
use serde_json::json;
use uuid::Uuid;

#[test]
fn reminder_fires_once_for_local_calendar_event() {
    let Some(paths) = isolated_profile("calendar::reminder_fires_once_for_local_calendar_event")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "calendar@example.test", ProtocolKind::ImapSmtp);
    let other = account(
        &store,
        "other-calendar@example.test",
        ProtocolKind::ImapSmtp,
    );
    let start = 1_900_000_000;
    let event = calendar::calendar_event_upsert(request(json!({
        "account_id": owner.id, "title": "Fixture appointment",
        "start_epoch_secs": start, "end_epoch_secs": start + 1_800,
        "timezone": "UTC", "attendees": [{"address": "participant@example.test"}],
        "reminders": [{"offset_minutes": -15, "method": "display"}]
    })))
    .unwrap();
    let list = |account_id| {
        calendar::calendar_event_list(request(json!({
        "account_id": account_id, "range_start_epoch_secs": start - 1, "range_end_epoch_secs": start + 1_801,
    }))).unwrap()
    };
    let events = list(owner.id);
    assert_eq!(events[0].event_id, event.event_id);
    assert_eq!(events[0].attendees[0].address, "participant@example.test");
    assert!(list(other.id).is_empty());
    let due = |epoch| {
        calendar::calendar_reminders_due(request(json!({"now_epoch_secs": epoch}))).unwrap()
    };
    assert!(due(start - 901).is_empty());
    let reminders = due(start - 900);
    assert_eq!(reminders.len(), 1);
    assert_eq!(
        reminders[0].event_id.as_deref(),
        Some(event.event_id.as_str())
    );
    calendar::calendar_reminder_mark_triggered(request(json!({
        "reminder_id": reminders[0].reminder_id
    })))
    .unwrap();
    assert!(due(start - 900).is_empty());
    calendar::calendar_event_delete(request(json!({"event_id": event.event_id}))).unwrap();
    assert!(list(owner.id).is_empty());
}

#[test]
fn invitation_preview_and_decline_leave_no_event_until_accepted() {
    let Some(paths) =
        isolated_profile("calendar::invitation_preview_and_decline_leave_no_event_until_accepted")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "calendar@example.test", ProtocolKind::ImapSmtp);
    let ics = concat!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
        "UID:appointment@example.test\r\nSUMMARY:Planning\r\n",
        "DTSTART:20270115T020000Z\r\nDTEND:20270115T030000Z\r\n",
        "ORGANIZER:mailto:organizer@example.test\r\n",
        "ATTENDEE;RSVP=TRUE:mailto:calendar@example.test\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    let preview = calendar::calendar_invite_preview(request(json!({
        "account_id": owner.id, "ics": ics,
    })))
    .unwrap();
    let read = || {
        calendar::calendar_event_list(request(json!({
            "account_id": owner.id,
            "range_start_epoch_secs": preview.start_epoch_secs - 1,
            "range_end_epoch_secs": preview.end_epoch_secs + 1,
        })))
        .unwrap()
    };
    let handle = |response: &str| {
        calendar::calendar_invite_handle(request(json!({
            "account_id": owner.id, "ics": ics, "response": response,
        })))
    };
    assert_eq!(preview.title, "Planning");
    assert_eq!(preview.attendees[0].address, owner.email);
    assert!(read().is_empty());
    assert!(
        handle("unknown")
            .unwrap_err()
            .contains("unknown calendar invite response")
    );
    let declined = handle("declined").unwrap();
    assert_eq!(declined.partstat, "DECLINED");
    assert!(declined.event_id.is_none());
    assert!(read().is_empty());
    let accepted = handle("accepted").unwrap();
    assert_eq!(accepted.partstat, "ACCEPTED");
    assert_eq!(accepted.method, "REQUEST");
    assert!(accepted.rsvp_reply_required);
    let events = read();
    assert_eq!(events.len(), 1);
    assert_eq!(Some(&events[0].event_id), accepted.event_id.as_ref());
    assert_eq!(events[0].start_epoch_secs, preview.start_epoch_secs);
}

#[test]
fn calendar_sync_persists_cursor_pending_work_and_resolved_conflicts() {
    let Some(paths) = isolated_profile(
        "calendar::calendar_sync_persists_cursor_pending_work_and_resolved_conflicts",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "calendar-sync@example.test", ProtocolKind::ImapSmtp);
    let event = calendar::calendar_event_upsert(request(json!({
        "account_id": owner.id, "title": "Planning", "timezone": "UTC",
        "start_epoch_secs": 100, "end_epoch_secs": 200,
        "attendees": [], "reminders": [],
    })))
    .unwrap();
    let state = |provider| {
        request(json!({
            "account_id": owner.id, "provider": provider, "calendar_id": "planning",
        }))
    };
    assert!(calendar::calendar_sync_state_get(state("invalid")).is_err());
    calendar::calendar_sync_state_upsert(request(json!({
        "account_id": owner.id, "provider": "caldav", "calendar_id": "planning",
        "cursor": "cursor-7", "ctag": "tag-1", "last_synced_at_epoch_secs": 15,
    })))
    .unwrap();
    let stored = calendar::calendar_sync_state_get(state("caldav")).unwrap();
    assert_eq!(stored.cursor.as_deref(), Some("cursor-7"));
    assert_eq!(stored.ctag.as_deref(), Some("tag-1"));
    assert_eq!(stored.last_synced_at_epoch_secs, Some(15));

    let op_id = Uuid::new_v4();
    let op = calendar::calendar_sync_operation_enqueue(request(json!({
        "operation_id": op_id, "account_id": owner.id, "provider": "caldav",
        "calendar_id": "planning", "event_id": event.event_id,
        "kind": "upload_create", "payload_json": "{}", "created_at_epoch_secs": 20,
    })))
    .unwrap();
    assert_eq!(op.status, "pending");
    let list = |status| {
        calendar::calendar_sync_operation_list(request(json!({
            "account_id": owner.id, "status": status,
        })))
    };
    assert!(list("unknown").is_err());
    let pending = list("pending").unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].event_id.as_ref(), Some(&event.event_id));
    assert_eq!(pending[0].operation_id, op_id.to_string());
    calendar::calendar_sync_operation_mark_done(request(json!({
        "operation_id": op_id, "completed_at_epoch_secs": 25,
    })))
    .unwrap();
    assert!(list("pending").unwrap().is_empty());
    let done = list("done").unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].completed_at_epoch_secs, Some(25));

    let conflict = calendar::calendar_sync_conflict_record(request(json!({
        "account_id": owner.id, "provider": "caldav", "calendar_id": "planning",
        "event_id": event.event_id, "local_rev": 1, "remote_etag": "new-tag",
        "remote_payload_json": "{}", "detected_at_epoch_secs": 26,
    })))
    .unwrap();
    let conflicts = |include_resolved| {
        calendar::calendar_sync_conflict_list(request(json!({
            "account_id": owner.id, "include_resolved": include_resolved,
        })))
        .unwrap()
    };
    assert_eq!(conflicts(false)[0].remote_etag.as_deref(), Some("new-tag"));
    calendar::calendar_sync_conflict_resolve(request(json!({
        "conflict_id": conflict.conflict_id, "resolution": "keep_local",
        "resolved_at_epoch_secs": 29,
    })))
    .unwrap();
    assert!(conflicts(false).is_empty());
    let resolved = conflicts(true);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].conflict_id, conflict.conflict_id);
    assert_eq!(resolved[0].resolution.as_deref(), Some("keep_local"));
    assert_eq!(resolved[0].resolved_at_epoch_secs, Some(29));
}
