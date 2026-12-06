use super::process_due;
use crate::tests::{
    account_for_test, custom_folder_for_test, message_for_test, profile::isolated_profile,
};
use mailbox_storage::MailboxStore;
use std::time::Duration;

#[tokio::test]
async fn b5b_due_snooze_restores_origin_after_unlock_and_leaves_future_mail() {
    let Some(paths) = isolated_profile(concat!(
        "message::snooze::snooze_tests::",
        "b5b_due_snooze_restores_origin_after_unlock_and_leaves_future_mail"
    )) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = account_for_test("reminder@example.test");
    store.insert_account(&account).unwrap();
    let origin = custom_folder_for_test(account.id, "Origin");
    let moved = custom_folder_for_test(account.id, "Moved");
    store.insert_folder(&origin).unwrap();
    store.insert_folder(&moved).unwrap();
    let expired = message_for_test(account.id, origin.id, "Expired reminder");
    let later = message_for_test(account.id, origin.id, "Future reminder");
    store.insert_message_envelope(&expired).unwrap();
    store.insert_message_envelope(&later).unwrap();
    let now = crate::runtime::now();
    let due = now - 60;
    let future = now + 3600;
    store
        .snooze_message(expired.id, Some(due), due - 1)
        .unwrap();
    store.snooze_message(later.id, Some(future), now).unwrap();
    store
        .move_message_to_folder_with_outbox(expired.id, moved.id, &[])
        .unwrap();
    assert_eq!(
        store.message_envelope(expired.id).unwrap().folder_id,
        moved.id
    );

    let passphrase = "isolated-snooze-fixture";
    let lock_request = |enabled| crate::dtos::AppLockSetRequestDto {
        enabled,
        passphrase: Some(passphrase.to_owned()),
        auto_lock_timeout_secs: None,
        max_failed_attempts: None,
    };
    crate::system::app_lock_set(lock_request(true)).unwrap();
    assert!(crate::system::app_lock_lock().unwrap().locked);
    assert_eq!(process_due().await.unwrap(), Duration::from_mins(1));
    assert_eq!(store.next_snooze_due().unwrap(), Some(due));
    assert!(
        !crate::system::app_lock_unlock(crate::dtos::AppLockUnlockRequestDto {
            passphrase: passphrase.to_owned(),
        })
        .unwrap()
        .locked
    );

    assert_eq!(process_due().await.unwrap(), Duration::from_millis(100));
    let mut envelopes = [
        store.message_envelope(expired.id).unwrap(),
        store.message_envelope(later.id).unwrap(),
    ];
    store.enrich_message_envelopes(&mut envelopes).unwrap();
    assert_eq!(envelopes[0].folder_id, origin.id);
    assert_eq!(envelopes[0].snoozed_until_epoch, None);
    assert_eq!(envelopes[1].snoozed_until_epoch, Some(future));
    assert_eq!(store.next_snooze_due().unwrap(), Some(future));
    assert_eq!(process_due().await.unwrap(), Duration::from_mins(1));
    assert_eq!(store.next_snooze_due().unwrap(), Some(future));
}
