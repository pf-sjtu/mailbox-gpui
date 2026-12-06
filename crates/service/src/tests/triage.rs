//! AI 自动分级流水线相关 app 层测试：DTO 钳制、manifest 契约、缺失日期回填。

use super::*;

#[test]
fn ai_triage_config_dto_clamps_numeric_fields() {
    let dto = AiTriageConfigDto {
        auto_download_enabled: true,
        auto_summary_enabled: true,
        scope_days: 0,
        body_concurrency: 99,
        llm_concurrency: 0,
        cleanup_threshold: 9,
        keep_bonus: 200,
        show_importance_on_cards: true,
        show_trash_unread_badge: false,
    }
    .clamped();
    assert_eq!(dto.scope_days, 1);
    assert_eq!(dto.body_concurrency, 8);
    assert_eq!(dto.llm_concurrency, 1);
    assert_eq!(dto.cleanup_threshold, 5);
    assert_eq!(dto.keep_bonus, 5);

    // 与 core 配置互转不丢字段
    let config = dto.into_config();
    assert!(config.auto_download_enabled);
    assert_eq!(config.scope_days, 1);
    let roundtrip = AiTriageConfigDto::from_config(&config);
    assert_eq!(roundtrip.scope_days, 1);
    assert!(roundtrip.show_importance_on_cards);
}

#[test]
fn manifest_registers_triage_commands_and_event() {
    let manifest = app_bridge_manifest();
    for command in [
        // Jev 先验评分命令也必须在 IPC manifest 里登记。
        "jev_config_get",
        "jev_config_set",
        "jev_config_test",
        "jev_status",
        "jev_rank_now",
        "ai_triage_config_get",
        "ai_triage_config_set",
        "ai_triage_status",
        "ai_triage_run_now",
        "ai_message_summary_get",
        "ai_cleanup_candidates",
        "ai_message_keep",
        "ai_message_unkeep",
    ] {
        assert!(
            manifest.commands.contains(&command),
            "manifest 缺少命令 {command}"
        );
    }
    assert!(manifest.events.contains(&"ai://message_summary"));
}

#[test]
fn heal_missing_dates_backfills_from_mime_date_and_skips_bare_html() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");

    let account = account_for_test("heal@example.com");
    store.insert_account(&account).expect("account inserts");
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).expect("folder inserts");

    // 缺 date_epoch + 有合法 RFC822 正文（含 Date 头）→ 应回填
    let dated = message_for_test(account.id, inbox.id, "dated");
    store
        .insert_message_envelope(&dated)
        .expect("inserts dated");
    attach_rfc822_body(
        &store,
        &paths,
        dated.id,
        "From: a@example.com\r\nSubject: dated\r\nDate: Tue, 1 Apr 2025 10:00:00 +0000\r\n\r\nhi",
    );

    // 缺 date_epoch + 裸 HTML 片段（非 RFC822）→ 保持 NULL
    let bare_html = message_for_test(account.id, inbox.id, "html-only");
    store
        .insert_message_envelope(&bare_html)
        .expect("inserts html");
    attach_rfc822_body(
        &store,
        &paths,
        bare_html.id,
        "<html><body>no headers</body></html>",
    );

    let healed = crate::system::heal_missing_dates_at(&paths).expect("heal runs");
    assert_eq!(healed, 1);

    assert_eq!(
        store
            .message_envelope(dated.id)
            .expect("envelope")
            .date_epoch,
        Some(1_743_501_600)
    );
    assert_eq!(
        store
            .message_envelope(bare_html.id)
            .expect("envelope")
            .date_epoch,
        None,
        "裸 HTML 不得回填"
    );

    // 无候选时再跑一次：开销只是一次空查询，幂等
    assert_eq!(
        crate::system::heal_missing_dates_at(&paths).expect("second run"),
        0
    );
}

#[test]
fn heal_reverts_created_at_backfill_then_applies_mime_date() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");

    let account = account_for_test("heal2@example.com");
    store.insert_account(&account).expect("account inserts");
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).expect("folder inserts");

    // 模拟历史污染：date_epoch 被写成 created_at（本地入库时间），
    // 且 BODY: 失败已判死——但正文 blob 是含 Date 头的真 RFC822。
    let polluted = message_for_test(account.id, inbox.id, "polluted");
    store
        .insert_message_envelope(&polluted)
        .expect("inserts polluted");
    store
        .set_message_created_at(polluted.id, "2020-01-01 00:00:00")
        .expect("created_at set");
    store
        .update_message_date_epoch(polluted.id, 1_577_836_800)
        .expect("polluted date written");
    attach_rfc822_body(
        &store,
        &paths,
        polluted.id,
        "From: a@example.com\r\nSubject: polluted\r\nDate: Tue, 1 Apr 2025 10:00:00 +0000\r\n\r\nhi",
    );
    for _ in 0..3 {
        store
            .record_message_ai_failure(polluted.id, "BODY:envelope match failed", 100)
            .expect("failure recorded");
    }

    let healed = crate::system::heal_missing_dates_at(&paths).expect("heal runs");
    assert_eq!(healed, 1, "污染行应先 revert 为 NULL 再被 MIME Date 修复");

    assert_eq!(
        store
            .message_envelope(polluted.id)
            .expect("envelope")
            .date_epoch,
        Some(1_743_501_600),
        "应修复为 MIME Date 而非入库时间"
    );
}

#[test]
fn heal_missing_dates_continues_after_the_first_slice_budget() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = account_for_test("history@example.test");
    store.insert_account(&account).unwrap();
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).unwrap();
    let mut ids = Vec::new();
    for index in 0..1_205 {
        let mut row = message_for_test(account.id, inbox.id, "Historical message");
        row.id = Uuid::from_u128(index + 1);
        store.insert_message_envelope(&row).unwrap();
        attach_rfc822_body(
            &store,
            &paths,
            row.id,
            "From: a@example.test\r\nSubject: Historical message\r\nDate: Tue, 1 Apr 2025 10:00:00 +0000\r\n\r\nhi",
        );
        ids.push(row.id);
    }
    assert_eq!(
        crate::system::heal_missing_dates_at(&paths).unwrap(),
        ids.len()
    );
    assert!(
        ids.into_iter()
            .all(|id| store.message_envelope(id).unwrap().date_epoch == Some(1_743_501_600))
    );
}
