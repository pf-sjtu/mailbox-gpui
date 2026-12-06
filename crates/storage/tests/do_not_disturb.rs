//! 通知免打扰时段测试。

use mailbox_core::DoNotDisturbSchedule;
use mailbox_storage::MailboxStore;

#[test]
fn cross_midnight_do_not_disturb_window_suppresses_normal_mail() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let schedule = DoNotDisturbSchedule {
        enabled: true,
        start_minute: 22 * 60,
        end_minute: 7 * 60,
        suppress_vip: false,
    };

    store
        .upsert_do_not_disturb_schedule(&schedule)
        .expect("schedule upserts");

    assert!(
        store
            .do_not_disturb_active_at(2 * 60, false)
            .expect("dnd checks")
    );
    assert!(
        !store
            .do_not_disturb_active_at(12 * 60, false)
            .expect("dnd checks")
    );
}

#[test]
fn disabled_do_not_disturb_never_suppresses() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: false,
            start_minute: 0,
            end_minute: 24 * 60,
            suppress_vip: true,
        })
        .expect("schedule upserts");

    assert!(
        !store
            .do_not_disturb_active_at(3 * 60, false)
            .expect("dnd checks")
    );
}

#[test]
fn vip_can_bypass_normal_dnd_unless_complete_dnd_enabled() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: true,
            start_minute: 9 * 60,
            end_minute: 17 * 60,
            suppress_vip: false,
        })
        .expect("schedule upserts");

    assert!(
        !store
            .do_not_disturb_active_at(10 * 60, true)
            .expect("vip bypasses normal dnd")
    );

    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: true,
            start_minute: 9 * 60,
            end_minute: 17 * 60,
            suppress_vip: true,
        })
        .expect("schedule upserts");
    assert!(
        store
            .do_not_disturb_active_at(10 * 60, true)
            .expect("complete dnd suppresses vip")
    );
}
