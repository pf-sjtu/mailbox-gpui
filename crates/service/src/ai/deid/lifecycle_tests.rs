use super::*;
use crate::tests::{account_for_test, folder_for_test, message_for_test};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_manifest_cache_hit_skips_deid_server_spawn_and_miss_fails_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let models = dir.path().join("models");
    std::fs::create_dir_all(&models).expect("mkdir");
    std::fs::write(
        models.join("manifest.json"),
        r#"{"model_version":"m2","files":{"a.onnx":"00"}}"#,
    )
    .expect("write manifest");
    // 指向不存在端口与临时目录下的 server_path，保证即使尝试连接或拉起也会立刻失败。
    let fake_exe = dir.path().join("deid-server.exe");
    let mut cfg = AppConfig::default();
    cfg.deid.enabled = true;
    cfg.deid.base_url = "http://127.0.0.1:1".to_owned();
    cfg.deid.server_path = Some(fake_exe.to_string_lossy().into_owned());

    let expected_policy = offline_expected_policy(&cfg.deid).expect("offline policy");
    assert_eq!(expected_policy, "rules2+m2+merge1");
    assert!(!managed::eager_warmup_enabled());

    let db_dir = tempfile::tempdir().expect("db tempdir");
    let paths = AppPaths::from_config_dir(db_dir.path());
    let db = DbService::open_app(&paths).expect("db opens");

    let text = "联系人张三电话13912345678";
    let text_hash = sha256_hex(text);
    let policy_copy = expected_policy.clone();

    let message_id = db
        .write(move |store| {
            let account = account_for_test("deid-lazy@example.com");
            let folder = folder_for_test(account.id, "Inbox", mailbox_core::SpecialUse::Inbox);
            let message = message_for_test(account.id, folder.id, "Deid Lazy");
            let msg_id = message.id;
            store.insert_account(&account)?;
            store.insert_folder(&folder)?;
            store.insert_message_envelope(&message)?;
            let entity = store.deid_entity_get_or_create("PERSON", "张三", "张三")?;
            store.message_deid_put(
                &msg_id.to_string(),
                &text_hash,
                &policy_copy,
                "m2",
                &[mailbox_storage::DeidSpan {
                    start: 3,
                    end: 5,
                    entity_id: u32::try_from(entity.id).unwrap_or(0),
                    split: 0,
                }],
            )?;
            Ok(msg_id)
        })
        .await
        .expect("seed message deid");

    let mut session =
        deid_session_lazy(&cfg, db, Some("tok".to_owned()), Some(expected_policy)).expect("lazy");
    session.pipeline = Some(Pipeline::Manual);
    let reuse_before = mailbox_core::get_summary("ai.manual.archive_reuse").count;
    assert!(session.client.is_none());

    // 100% 命中 message_deid：不拉起子进程、不发 HTTP，直接返回占位符。
    let out = prepare_ai_text(&mut session, DeidSubject::Message { message_id }, text)
        .await
        .expect("cache hit must succeed offline");
    assert_eq!(out, "联系人[[PERSON_1]]电话13912345678");
    assert!(session.client.is_none());
    assert_eq!(restore_ai_output(&session, &out), text);
    assert!(mailbox_core::get_summary("ai.manual.archive_reuse").count > reuse_before);

    // 未命中（Adhoc / 新文本）：触发按需连接与 fail-closed，绝不返回明文。
    let err = ensure_session_ready_within(
        &mut session,
        Duration::from_millis(40),
        Duration::from_millis(10),
    )
    .await
    .expect_err("miss on unreachable server must fail-closed");
    let code_msg = deid_gate_error(&err);
    assert!(
        code_msg.contains("DEID_"),
        "expected structured DEID_* error, got {code_msg}"
    );
}
