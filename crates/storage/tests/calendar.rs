//! 日历事件 CRUD、范围视图与提醒测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, CalendarEvent, CalendarInviteResponse, CalendarReminder,
    CalendarReminderMethod, EmailAddress, ProtocolKind,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn upserts_lists_ranges_and_deletes_calendar_events() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let event = calendar_event(account.id, "Planning", 1_000, 1_600);

    store.upsert_calendar_event(&event).expect("event upserts");

    let events = store
        .list_calendar_events(account.id, 900, 1_100)
        .expect("range lists");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Planning");
    assert_eq!(events[0].attendees[0].address, "alice@example.com");
    assert_eq!(events[0].reminders[0].offset_minutes, -15);

    assert!(
        store
            .list_calendar_events(account.id, 1_700, 2_000)
            .expect("outside range")
            .is_empty()
    );

    store
        .delete_calendar_event(event.id)
        .expect("event deletes");
    assert!(
        store
            .list_calendar_events(account.id, 900, 1_100)
            .expect("range lists")
            .is_empty()
    );
}

#[test]
fn rejects_calendar_event_ending_before_start() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let event = calendar_event(account.id, "Broken", 2_000, 1_000);

    assert!(store.upsert_calendar_event(&event).is_err());
}

#[test]
fn lists_due_calendar_reminders_once() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let event = calendar_event(account.id, "Planning", 1_000, 1_600);
    store.upsert_calendar_event(&event).expect("event upserts");

    let due = store
        .list_due_calendar_reminders(100)
        .expect("due reminders list");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].event_id, event.id);

    store
        .mark_calendar_reminder_triggered(due[0].id)
        .expect("reminder marks");
    assert!(
        store
            .list_due_calendar_reminders(100)
            .expect("due reminders list")
            .is_empty()
    );
}

#[test]
fn accepts_icalendar_request_into_local_calendar_event() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);

    let result = store
        .handle_calendar_invite(
            account.id,
            sample_invite(),
            CalendarInviteResponse::Accepted,
        )
        .expect("invite handles");

    assert_eq!(result.method, "REQUEST");
    assert_eq!(result.partstat, "ACCEPTED");
    assert!(result.event_id.is_some());
    let events = store
        .list_calendar_events(account.id, 1_799_000_000, 1_800_000_000)
        .expect("events list");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Board Meeting");
    assert_eq!(events[0].location.as_deref(), Some("Room 1"));
    assert_eq!(events[0].attendees[0].address, "attendee@example.com");
}

#[test]
fn declining_icalendar_request_returns_rsvp_without_creating_event() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);

    let result = store
        .handle_calendar_invite(
            account.id,
            sample_invite(),
            CalendarInviteResponse::Declined,
        )
        .expect("invite handles");

    assert_eq!(result.partstat, "DECLINED");
    assert!(result.event_id.is_none());
    assert!(
        store
            .list_calendar_events(account.id, 1_799_000_000, 1_800_000_000)
            .expect("events list")
            .is_empty()
    );
}

fn calendar_event(account_id: Uuid, title: &str, start: i64, end: i64) -> CalendarEvent {
    let event_id = Uuid::new_v4();
    CalendarEvent {
        id: event_id,
        account_id,
        title: title.to_owned(),
        start_epoch_secs: start,
        end_epoch_secs: end,
        all_day: false,
        timezone: "Asia/Singapore".to_owned(),
        location: Some("Room 1".to_owned()),
        description: Some("Weekly planning".to_owned()),
        attendees: vec![EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }],
        reminders: vec![CalendarReminder {
            id: Uuid::new_v4(),
            event_id,
            offset_minutes: -15,
            method: CalendarReminderMethod::Display,
            triggered: false,
        }],
        rrule: None,
        rev: 1,
    }
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

fn sample_invite() -> &'static str {
    "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:meeting-1@example.com\r\nSUMMARY:Board Meeting\r\nDTSTART:20270115T020000Z\r\nDTEND:20270115T030000Z\r\nLOCATION:Room 1\r\nDESCRIPTION:Discuss plan\r\nORGANIZER;CN=Boss:mailto:boss@example.com\r\nATTENDEE;CN=Example User:mailto:attendee@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
}
