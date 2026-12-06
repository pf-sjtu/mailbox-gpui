//! 配置加载 smoke test。

use mailbox_core::AppConfig;

#[test]
fn default_config_keeps_safe_values() {
    let config = AppConfig::default();

    assert_eq!(config.llm.max_tokens, 512);
    assert_eq!(config.llm.timeout_secs, 30);
    assert!(!config.llm.enabled);
    assert!(!config.llm.privacy_notice_acknowledged);
    assert_eq!(config.temp_mail.poll_interval_secs, 10);
}

#[test]
fn llm_privacy_notice_defaults_for_existing_settings_json() {
    let text = r#"{
        "llm": {
            "base_url": null,
            "model": "llama3.2",
            "max_tokens": 512,
            "temperature": "0.3",
            "timeout_secs": 30,
            "summarize_max_input_chars": 6000,
            "enabled": false
        },
        "oauth": {
            "google_client_id": null,
            "microsoft_client_id": null
        },
        "temp_mail": {
            "worker_domain": null,
            "email_domain": null,
            "poll_interval_secs": 10
        },
        "database_encryption": {
            "enabled": false
        },
        "app_lock": {
            "enabled": false,
            "auto_lock_timeout_secs": null,
            "max_failed_attempts": 5
        },
        "default_proxy": null,
        "account_policies": {}
    }"#;

    let config: AppConfig = serde_json::from_str(text).expect("legacy settings loads");

    assert!(!config.llm.privacy_notice_acknowledged);
}
