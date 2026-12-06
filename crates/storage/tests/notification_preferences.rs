//! 账户与文件夹通知粒度偏好测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, Folder, NotificationMode, NotificationPreference,
    ProtocolKind, SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn account_notification_preference_controls_account_only() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let first = seed_account(&store, "first@example.com");
    let second = seed_account(&store, "second@example.com");
    let disabled = NotificationPreference {
        account_id: first.id,
        folder_id: None,
        mode: NotificationMode::Off,
        sound: false,
    };

    store
        .upsert_notification_preference(&disabled)
        .expect("preference upserts");

    assert_eq!(
        store
            .effective_notification_preference(first.id, None)
            .expect("first effective preference"),
        disabled
    );
    assert_eq!(
        store
            .effective_notification_preference(second.id, None)
            .expect("second effective preference")
            .mode,
        NotificationMode::Banner
    );
}

#[test]
fn folder_notification_preference_overrides_account_default() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store, "user@example.com");
    let inbox = seed_folder(&store, account.id, Some(SpecialUse::Inbox));
    let account_pref = NotificationPreference {
        account_id: account.id,
        folder_id: None,
        mode: NotificationMode::Banner,
        sound: true,
    };
    let folder_pref = NotificationPreference {
        account_id: account.id,
        folder_id: Some(inbox.id),
        mode: NotificationMode::CountOnly,
        sound: false,
    };

    store
        .upsert_notification_preference(&account_pref)
        .expect("account preference upserts");
    store
        .upsert_notification_preference(&folder_pref)
        .expect("folder preference upserts");

    assert_eq!(
        store
            .effective_notification_preference(account.id, Some(inbox.id))
            .expect("folder effective preference"),
        folder_pref
    );
    assert_eq!(
        store
            .list_notification_preferences(account.id)
            .expect("preferences list"),
        vec![account_pref, folder_pref]
    );
}

#[test]
fn clears_folder_notification_preference_back_to_account_default() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store, "user@example.com");
    let inbox = seed_folder(&store, account.id, Some(SpecialUse::Inbox));
    let folder_pref = NotificationPreference {
        account_id: account.id,
        folder_id: Some(inbox.id),
        mode: NotificationMode::Off,
        sound: false,
    };
    store
        .upsert_notification_preference(&folder_pref)
        .expect("folder preference upserts");

    store
        .clear_notification_preference(account.id, Some(inbox.id))
        .expect("folder preference clears");

    let effective = store
        .effective_notification_preference(account.id, Some(inbox.id))
        .expect("effective preference");
    assert_eq!(effective.mode, NotificationMode::Banner);
    assert!(effective.sound);
}

fn seed_account(store: &MailboxStore, email: &str) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: email.to_owned(),
        display_name: email.to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

fn seed_folder(store: &MailboxStore, account_id: Uuid, special_use: Option<SpecialUse>) -> Folder {
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use,
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("folder inserts");
    folder
}
