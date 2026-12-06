use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::notifications;
use mailbox_storage::MailboxStore;
use serde_json::json;
use uuid::Uuid;

#[test]
fn folder_notification_preference_overrides_account_and_dnd_wraps_midnight() {
    let Some(paths) = isolated_profile(
        "notifications::folder_notification_preference_overrides_account_and_dnd_wraps_midnight",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "notifications@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let effective = || {
        notifications::notification_preference_effective(request(json!({
            "account_id": owner.id, "folder_id": inbox.id
        })))
        .unwrap()
    };
    assert_eq!(effective().mode, "banner");
    notifications::notification_preference_upsert(request(json!({
        "account_id": owner.id, "mode": "count_only", "sound": false
    })))
    .unwrap();
    assert_eq!(effective().mode, "count_only");
    assert!(!effective().sound);
    notifications::notification_preference_upsert(request(json!({
        "account_id": owner.id, "folder_id": inbox.id, "mode": "banner", "sound": true
    })))
    .unwrap();
    let preferences = notifications::notification_preference_list(request(json!({
        "account_id": owner.id
    })))
    .unwrap();
    assert_eq!(preferences.len(), 2);
    assert_eq!(effective().mode, "banner");
    assert!(effective().sound);
    notifications::notification_preference_clear(request(json!({
        "account_id": owner.id, "folder_id": inbox.id
    })))
    .unwrap();
    assert_eq!(effective().mode, "count_only");

    notifications::do_not_disturb_upsert(request(json!({
        "enabled": true, "start_minute": 1_380, "end_minute": 420, "suppress_vip": false
    })))
    .unwrap();
    let schedule = notifications::do_not_disturb_get().unwrap();
    assert!(schedule.enabled);
    assert_eq!((schedule.start_minute, schedule.end_minute), (1_380, 420));
    let active = |minute, is_vip| {
        notifications::do_not_disturb_active(request(json!({
            "minute_of_day": minute, "is_vip": is_vip
        })))
        .unwrap()
        .active
    };
    assert!(active(1_400, false));
    assert!(active(30, false));
    assert!(!active(30, true));
    assert!(!active(720, false));
}

#[tokio::test]
async fn notification_activation_opens_only_delivered_mail_once_and_respects_lock() {
    use mailbox_service::{notifications::open, system};
    let Some(paths) = isolated_profile(
        "notifications::notification_activation_opens_only_delivered_mail_once_and_respects_lock",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(
        &store,
        "notification-open@example.test",
        ProtocolKind::Pop3Smtp,
    );
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let sent = message(&store, &inbox, "Delivered to system", 50);
    let unsent = message(&store, &inbox, "Never delivered", 51);
    store.record_mail_notification_delivered(sent, 60).unwrap();

    for rejected in [unsent, Uuid::new_v4()] {
        open::enqueue_open(rejected);
        assert!(
            open::notification_take_open_target()
                .await
                .unwrap()
                .is_none()
        );
    }
    system::app_lock_set(request(
        json!({"enabled": true, "passphrase": "fixture-lock"}),
    ))
    .unwrap();
    open::enqueue_open(sent);
    assert!(open::notification_take_open_target().await.is_err());
    system::app_lock_set(request(
        json!({"enabled": false, "passphrase": "fixture-lock"}),
    ))
    .unwrap();

    let target = open::notification_take_open_target()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(target.message_id, sent.to_string());
    assert_eq!(target.account_id, owner.id.to_string());
    assert_eq!(target.folder_id, inbox.id.to_string());
    assert_eq!(target.subject, "Delivered to system");
    assert_eq!(target.from_address, "sender@example.test");
    assert_eq!(target.date_epoch, Some(50));
    assert!(!target.seen);
    assert!(!store.message_envelope(sent).unwrap().seen);
    assert!(
        open::notification_take_open_target()
            .await
            .unwrap()
            .is_none()
    );
}
