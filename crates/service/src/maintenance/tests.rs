use super::*;

fn file(root: &Path, name: &str, age: Duration) {
    let handle = fs::File::create(root.join(name)).unwrap();
    handle
        .set_times(fs::FileTimes::new().set_modified(SystemTime::now() - age))
        .unwrap();
}

#[test]
fn orphan_gc_preserves_inflight_and_recent_files_and_resumes_bounded_tail() {
    let dir = tempfile::tempdir().unwrap();
    let blobs = BlobStore::open(dir.path()).unwrap();
    let store = MailboxStore::open(":memory:").unwrap();
    file(dir.path(), "a-held", Duration::from_hours(48));
    file(dir.path(), "b-old", Duration::from_hours(48));
    file(dir.path(), "c-recent", Duration::ZERO);
    let guard = blobs.acquire_inflight_guard("a-held").unwrap();
    let candidates = ["a-held", "b-old", "c-recent"].map(str::to_owned);
    let (deleted, deferred) = orphan_gc(&store, &blobs, 1, &candidates).unwrap();
    assert_eq!(deleted, 0, "an in-flight file was not physically deleted");
    assert!(dir.path().join("a-held").is_file());
    assert!(dir.path().join("b-old").is_file());

    let (deleted, _) = orphan_gc(&store, &blobs, 10, &deferred).unwrap();
    assert_eq!(deleted, 1);
    assert!(!dir.path().join("b-old").exists());
    assert!(dir.path().join("c-recent").is_file());
    drop(guard);
}

#[test]
fn pending_cache_pages_use_fast_deadline_without_resetting_regular_scan_deadline() {
    let now = Instant::now();
    let ordinary = now + ACTIVE_SCAN_STEP_INTERVAL;
    let full = now + MAINTENANCE_INTERVAL;
    assert_eq!(
        next_maintenance_sleep(
            now,
            full,
            ordinary,
            None,
            Some(now + ACTIVE_EVICTION_STEP_INTERVAL)
        ),
        ACTIVE_EVICTION_STEP_INTERVAL,
    );
    assert_eq!(
        next_maintenance_sleep(now, full, ordinary, None, None),
        ACTIVE_SCAN_STEP_INTERVAL,
    );
    assert_eq!(
        next_maintenance_sleep(now, full, ordinary, Some(Duration::from_hours(6)), None),
        Duration::from_hours(6),
    );
}

#[test]
fn wal_truncate_retry_is_bounded_and_only_while_busy() {
    let max = super::CHECKPOINT_TRUNCATE_ATTEMPTS;
    // 有活跃读者时按上限重试，到达最后一轮就如实上报失败。
    assert!(super::checkpoint_retry_delay(1, true, max).is_some());
    assert!(super::checkpoint_retry_delay(max, true, max).is_none());
    // 非 busy（已完成或其它原因未完成）不重试，避免无意义等待。
    assert!(super::checkpoint_retry_delay(1, false, max).is_none());
}
