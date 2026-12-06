use super::*;
use mailbox_core::AppPaths;
use mailbox_storage::DbService;
use std::time::{Duration, Instant};

const BATCH: u32 = 32;

#[test]
fn refresh_applies_notification_policy_changes_after_batch_read() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let mail = message(account.id, inbox.id, "Notification policy changed");
    store.insert_message_envelope(&mail).unwrap();
    let candidate = store
        .new_mail_notification_candidate(mail.id, true, 80)
        .unwrap()
        .unwrap();
    store
        .persist_notification_intents_for_commit("policy", &[candidate])
        .unwrap();
    let mut batch = store
        .pending_notification_dispatch_batch(BATCH, 59, true)
        .unwrap();
    let (intent, planned) = batch.pop().unwrap();
    assert_eq!(planned, NotificationDispatchAction::Banner { sound: true });
    for (folder_id, mode, expected) in [
        (
            None,
            NotificationMode::Off,
            NotificationDispatchAction::Suppress("PREFERENCE_OFF"),
        ),
        (
            Some(inbox.id),
            NotificationMode::CountOnly,
            NotificationDispatchAction::CountOnly,
        ),
        (
            Some(inbox.id),
            NotificationMode::Banner,
            NotificationDispatchAction::Banner { sound: false },
        ),
        (
            Some(inbox.id),
            NotificationMode::Off,
            NotificationDispatchAction::Suppress("PREFERENCE_OFF"),
        ),
    ] {
        store
            .upsert_notification_preference(&NotificationPreference {
                account_id: account.id,
                folder_id,
                mode,
                sound: false,
            })
            .unwrap();
        assert_eq!(
            store
                .refresh_notification_dispatch_action(&intent.commit_id, mail.id, planned, 59)
                .unwrap(),
            Some(expected),
        );
    }
}

#[test]
fn refresh_observes_dnd_boundary_and_revoked_vip_without_reviving_suppressed_intents() {
    use NotificationDispatchAction::{Banner, Suppress};
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let mut mail = message(account.id, inbox.id, "DND window changed");
    mail.from.address = "Alice+burst@EXAMPLE.COM".to_owned();
    store.insert_message_envelope(&mail).unwrap();
    let candidate = store
        .new_mail_notification_candidate(mail.id, true, 80)
        .unwrap()
        .unwrap();
    store
        .persist_notification_intents_for_commit("policy", &[candidate])
        .unwrap();
    let mut schedule = DoNotDisturbSchedule {
        enabled: true,
        start_minute: 60,
        end_minute: 90,
        suppress_vip: false,
    };
    store.upsert_do_not_disturb_schedule(&schedule).unwrap();
    let mut batch = store
        .pending_notification_dispatch_batch(BATCH, 59, true)
        .unwrap();
    let (intent, planned) = batch.pop().unwrap();
    let refresh = |minute, action| {
        store
            .refresh_notification_dispatch_action(&intent.commit_id, mail.id, action, minute)
            .unwrap()
            .unwrap()
    };
    assert_eq!(planned, Banner { sound: true });
    assert_eq!(refresh(59, planned), planned);
    assert_eq!(refresh(60, planned), Suppress("DO_NOT_DISTURB"));

    let mut vip = vip_contact(account.id, "Alice", "alice@example.com");
    store.upsert_contact(&vip).unwrap();
    assert_eq!(refresh(60, planned), planned);
    schedule.suppress_vip = true;
    store.upsert_do_not_disturb_schedule(&schedule).unwrap();
    assert_eq!(refresh(60, planned), Suppress("DO_NOT_DISTURB"));
    schedule.suppress_vip = false;
    store.upsert_do_not_disturb_schedule(&schedule).unwrap();
    vip.contact.vip = false;
    store.upsert_contact(&vip).unwrap();
    let suppressed = refresh(60, planned);
    assert_eq!(suppressed, Suppress("DO_NOT_DISTURB"));
    assert_eq!(refresh(90, suppressed), suppressed);
    assert_eq!(refresh(90, planned), planned);

    schedule.enabled = false;
    store.upsert_do_not_disturb_schedule(&schedule).unwrap();
    let (_, planned) = store
        .pending_notification_dispatch_batch(BATCH, 65, true)
        .unwrap()
        .pop()
        .unwrap();
    schedule.enabled = true;
    store.upsert_do_not_disturb_schedule(&schedule).unwrap();
    assert_eq!(refresh(65, planned), Suppress("DO_NOT_DISTURB"));
}

#[test]
#[ignore = "synthetic disk SQLite / DB worker latency comparison"]
fn measure_notification_burst_decision_latency() {
    for (dnd_active, mixed) in [(false, false), (true, false), (true, true)] {
        let workspace = tempfile::tempdir().unwrap();
        let db = DbService::open_app(&AppPaths::from_config_dir(workspace.path())).unwrap();
        db.write_blocking(move |store| {
            let (account, inbox) = seed_account_and_folder(store, Some(SpecialUse::Inbox));
            store.upsert_contact(&vip_contact(account.id, "Alice", "alice@example.com"))?;
            store.upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
                enabled: dnd_active,
                start_minute: 0,
                end_minute: 24 * 60,
                suppress_vip: false,
            })?;
            for _ in 0..1024 {
                let mail = message(account.id, inbox.id, "Delivered history");
                store.insert_message_envelope(&mail)?;
                store.record_mail_notification_delivered(mail.id, 42)?;
            }
            let mut candidates = Vec::new();
            for index in 0..BATCH {
                let sender = if mixed && index % 2 == 0 {
                    "bob"
                } else {
                    "alice"
                };
                let mut mail = message(account.id, inbox.id, "Notification burst");
                mail.from.address = format!("{sender}+{index}@example.com");
                store.insert_message_envelope(&mail)?;
                candidates.extend(store.new_mail_notification_candidate(mail.id, true, 80)?);
            }
            store.persist_notification_intents_for_commit("burst", &candidates)?;
            Ok(())
        })
        .unwrap();

        let mut before = Vec::new();
        let mut after = Vec::new();
        for run in 0..110 {
            let start = Instant::now();
            let old = legacy_decisions(&db);
            let old_elapsed = start.elapsed();
            let start = Instant::now();
            let new = batched_decisions_with_refresh(&db);
            let new_elapsed = start.elapsed();
            assert_eq!(old, new);
            if run >= 10 {
                before.push(old_elapsed);
                after.push(new_elapsed);
            }
        }
        println!(
            "dnd_active={dnd_active} mixed={mixed} intents={BATCH} history=1024 warm_samples=100 old_ms={:?} new_ms={:?}",
            percentiles(&mut before),
            percentiles(&mut after)
        );
    }
}

fn legacy_decisions(db: &DbService) -> Vec<(Uuid, NotificationDispatchAction)> {
    db.read_blocking(|store| store.list_pending_notification_intents(BATCH))
        .unwrap()
        .into_iter()
        .map(|intent| {
            let id = intent.notification.message_id;
            let decision = db
                .read_blocking(move |store| {
                    let current = store.message_envelope(id)?;
                    let decision = store
                        .new_mail_notification_decision(id, true, 80, 60)?
                        .unwrap();
                    let preference = store.effective_notification_preference(
                        current.account_id,
                        Some(current.folder_id),
                    )?;
                    let delivered = store.mail_notification_already_delivered(id)?;
                    assert!(!current.seen && !delivered);
                    Ok(if decision.suppressed_by_dnd {
                        NotificationDispatchAction::Suppress("DO_NOT_DISTURB")
                    } else {
                        NotificationDispatchAction::Banner {
                            sound: preference.sound,
                        }
                    })
                })
                .unwrap();
            (id, decision)
        })
        .collect()
}

fn batched_decisions_with_refresh(db: &DbService) -> Vec<(Uuid, NotificationDispatchAction)> {
    db.read_blocking(|store| store.pending_notification_dispatch_batch(BATCH, 60, true))
        .unwrap()
        .into_iter()
        .map(|(intent, action)| {
            let id = intent.notification.message_id;
            let current = if matches!(action, NotificationDispatchAction::Suppress(_)) {
                action
            } else {
                db.read_blocking(move |store| {
                    store.refresh_notification_dispatch_action(&intent.commit_id, id, action, 60)
                })
                .unwrap()
                .unwrap()
            };
            (id, current)
        })
        .collect()
}

fn percentiles(samples: &mut [Duration]) -> [f64; 2] {
    samples.sort_unstable();
    [50, 95].map(|p| samples[(samples.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.0)
}
