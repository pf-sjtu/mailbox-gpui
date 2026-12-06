//! `~/.config/mailbox` 配置文件测试。

use mailbox_core::{APP_NAME, AccountPolicy, AppConfig, AppPaths, ThemePreferenceDto};

#[test]
fn app_paths_are_under_dot_config_mailbox() {
    let home = std::path::Path::new("C:/Users/example");
    let paths = AppPaths::from_home_dir(home);

    assert_eq!(paths.config_dir(), home.join(".config").join(APP_NAME));
    assert_eq!(
        paths.settings_file(),
        paths.config_dir().join("settings.json")
    );
    assert_eq!(
        paths.database_file(),
        paths.config_dir().join("mailbox.sqlite")
    );
    assert_eq!(paths.blob_dir(), paths.config_dir().join("blobs"));
}

#[test]
fn settings_round_trip_through_config_dir() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let mut config = AppConfig::default();
    config.llm.enabled = true;
    config.llm.model = Some("test-model".to_owned());
    config.theme = Some(ThemePreferenceDto {
        palette: "anthropic".to_owned(),
        mode: "dark".to_owned(),
    });

    config.account_policies.insert(
        "exampleuser@example.com".to_owned(),
        AccountPolicy {
            allow_automated_tests: false,
            allow_read_tests: true,
            allow_write_tests: false,
            allow_self_send_tests: true,
            read_only: true,
            temporary: false,
            skip_credentials: false,
            note: Some("公司邮箱，只读导入。".to_owned()),
        },
    );

    config
        .save_to_dir(temp_dir.path())
        .expect("settings save succeeds");
    let loaded = AppConfig::load_from_dir(temp_dir.path()).expect("settings load succeeds");

    config.updated_at_epoch_secs = loaded.updated_at_epoch_secs;
    assert_eq!(loaded, config);
    assert!(temp_dir.path().join("settings.json").exists());
}

#[test]
fn update_at_paths_serializes_concurrent_patches_without_losing_fields() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    AppConfig::load_from_paths(&paths).expect("initial config creates");

    std::thread::scope(|scope| {
        scope.spawn(|| {
            AppConfig::update_at_paths(&paths, |config| {
                config.llm.enabled = true;
            })
            .expect("llm patch saves");
        });
        scope.spawn(|| {
            AppConfig::update_at_paths(&paths, |config| {
                config.theme = Some(ThemePreferenceDto {
                    palette: "anthropic".to_owned(),
                    mode: "dark".to_owned(),
                });
            })
            .expect("theme patch saves");
        });
    });

    let config = AppConfig::load_from_paths(&paths).expect("patched config loads");
    assert!(config.llm.enabled);
    assert_eq!(
        config.theme,
        Some(ThemePreferenceDto {
            palette: "anthropic".to_owned(),
            mode: "dark".to_owned(),
        })
    );
}

#[test]
fn generic_patch_keeps_legacy_sync_preferences_unmigrated() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let config = AppConfig::load_from_paths(&paths).expect("initial config creates");
    config.save_to_paths(&paths).expect("config saves");

    AppConfig::update_at_paths(&paths, |_| {}).expect("patch saves");
    let updated = AppConfig::load_from_paths(&paths).expect("patched config loads");
    assert_eq!(updated.sync, None);
}

#[test]
fn compare_and_swap_rejects_a_stale_config_revision() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let initial = AppConfig::load_from_paths(&paths).expect("initial config creates");
    let updated = AppConfig::update_at_paths(&paths, |config| {
        config.llm.enabled = true;
    })
    .expect("unconditional patch saves");
    assert_eq!(updated.revision, initial.revision + 1);

    let error = AppConfig::update_at_paths_if_revision(&paths, initial.revision, |config| {
        config.llm.enabled = false;
    })
    .expect_err("stale revision must not overwrite newer settings");
    assert!(matches!(
        error,
        mailbox_core::AppError::Validation { ref code, .. } if code == "CONFIG_REVISION_CONFLICT"
    ));
    assert!(
        AppConfig::load_from_paths(&paths)
            .expect("settings still loads")
            .llm
            .enabled
    );
}

#[test]
#[cfg(windows)]
fn failed_atomic_replace_keeps_existing_settings_file() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    AppConfig::load_from_paths(&paths).expect("initial config creates");
    let settings_file = paths.settings_file();
    let before = std::fs::read(&settings_file).expect("reads initial settings");
    let mut permissions = std::fs::metadata(&settings_file)
        .expect("settings metadata")
        .permissions();
    let original_permissions = permissions.clone();
    permissions.set_readonly(true);
    std::fs::set_permissions(&settings_file, permissions).expect("marks settings readonly");

    let result = AppConfig::update_at_paths(&paths, |config| {
        config.llm.enabled = true;
    });

    std::fs::set_permissions(&settings_file, original_permissions)
        .expect("restores settings permissions");
    assert!(
        result.is_err(),
        "readonly destination rejects atomic replace"
    );
    assert_eq!(
        std::fs::read(&settings_file).expect("reads preserved settings"),
        before
    );
}
