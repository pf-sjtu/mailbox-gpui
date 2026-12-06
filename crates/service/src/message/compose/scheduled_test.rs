use super::*;

#[test]
fn scheduled_failure_event_requires_persisted_terminal_state() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = crate::tests::account_for_test("sender@example.test");
    let folder = crate::tests::folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let draft = crate::tests::outbound_for_test(&account.email);
    let conflicting =
        schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None).unwrap();
    let normal =
        schedule_draft_send(&store, &paths, &account, &draft, 201, 100, None, None).unwrap();
    let other_writer = MailboxStore::open_app_database(&paths).unwrap();
    let mut sends = 0;
    let mut notified = Vec::new();
    let sent = dispatch_due_scheduled_sends_with_notification(
        &store,
        &paths,
        &AppConfig::default(),
        220,
        |_, _, _| {
            if sends == 0 {
                assert_eq!(other_writer.fail_stale_scheduled_sends(0).unwrap(), 1);
            }
            sends += 1;
            Err("SMTP_SEND_FAILED: synthetic recipient rejection".to_owned())
        },
        |scheduled, status, reason| {
            let row = other_writer.scheduled_send(scheduled.id).unwrap();
            notified.push((
                scheduled.id,
                status,
                row.status,
                row.last_error.as_deref() == Some(reason),
            ));
        },
    )
    .unwrap();
    assert_eq!((sent, sends), (0, 2));
    assert_eq!(
        notified,
        vec![(
            normal.scheduled_send_id,
            ScheduledSendStatus::Failed,
            ScheduledSendStatus::Failed,
            true
        )]
    );
    let unchanged = store.scheduled_send(conflicting.scheduled_send_id).unwrap();
    assert_eq!(unchanged.status, ScheduledSendStatus::NeedsVerification);
    assert_eq!(unchanged.last_error.as_deref(), Some("COMPOSE_INTERRUPTED"));
}
