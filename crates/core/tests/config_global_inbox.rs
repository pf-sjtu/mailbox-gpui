//! 全局管理收件箱配置的向后兼容与局部更新。
use mailbox_core::AppConfig;

#[test]
fn global_inbox_defaults_off_for_new_and_legacy_config() {
    assert!(!AppConfig::default().temp_mail.global_inbox_enabled);
    let mut legacy = serde_json::to_value(AppConfig::default()).unwrap();
    legacy["temp_mail"]
        .as_object_mut()
        .unwrap()
        .remove("global_inbox_enabled");
    let config: AppConfig = serde_json::from_value(legacy).unwrap();
    assert!(!config.temp_mail.global_inbox_enabled);
}

#[test]
fn global_inbox_toggle_changes_only_its_field_in_isolated_settings() {
    let dir = tempfile::tempdir().unwrap();
    let paths = mailbox_core::AppPaths::from_config_dir(dir.path());
    AppConfig::update_at_paths(&paths, |config| {
        config.temp_mail.worker_domain = Some("example.invalid".into());
        config.temp_mail.poll_interval_secs = 37;
    })
    .unwrap();
    let mut before = serde_json::to_value(AppConfig::load_from_paths(&paths).unwrap()).unwrap();
    AppConfig::update_at_paths(&paths, |config| {
        config.temp_mail.global_inbox_enabled = true;
    })
    .unwrap();
    let mut after = serde_json::to_value(AppConfig::load_from_paths(&paths).unwrap()).unwrap();
    assert_eq!(after["temp_mail"]["global_inbox_enabled"], true);
    assert_eq!(
        after["revision"].as_u64().unwrap(),
        before["revision"].as_u64().unwrap() + 1
    );
    before["temp_mail"]
        .as_object_mut()
        .unwrap()
        .remove("global_inbox_enabled");
    after["temp_mail"]
        .as_object_mut()
        .unwrap()
        .remove("global_inbox_enabled");
    before
        .as_object_mut()
        .unwrap()
        .remove("updated_at_epoch_secs");
    after
        .as_object_mut()
        .unwrap()
        .remove("updated_at_epoch_secs");
    before.as_object_mut().unwrap().remove("revision");
    after.as_object_mut().unwrap().remove("revision");
    assert_eq!(before, after);
}
