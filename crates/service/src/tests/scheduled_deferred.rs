use super::*;

fn deferred_dispatch(error: &str) -> (u32, usize, usize) {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    for index in 0..2 {
        let account = account_for_test(&format!("scheduled-{index}@example.com"));
        let folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
        store.insert_account(&account).unwrap();
        store.insert_folder(&folder).unwrap();
        schedule_draft_send(
            &store,
            &paths,
            &account,
            &outbound_for_test(&account.email),
            200 + index,
            100,
            None,
            None,
        )
        .unwrap();
    }
    let mut calls = 0;
    let sent =
        dispatch_due_scheduled_sends(&store, &paths, &AppConfig::default(), 300, |_, _, _| {
            calls += 1;
            if calls == 1 {
                Err(error.to_owned())
            } else {
                Ok("synthetic-sent-id".to_owned())
            }
        })
        .unwrap();
    (
        sent,
        calls,
        store.list_due_scheduled_sends(300, 10).unwrap().len(),
    )
}

#[test]
fn scheduled_busy_account_returns_to_pending_and_next_account_runs() {
    assert_eq!(deferred_dispatch("SCHEDULED_ACCOUNT_BUSY"), (1, 2, 1));
}

#[test]
fn scheduled_lock_returns_to_pending_and_stops_dispatch_round() {
    assert_eq!(deferred_dispatch("APP_LOCKED"), (0, 1, 2));
}
