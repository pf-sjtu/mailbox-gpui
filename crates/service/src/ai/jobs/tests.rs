use super::*;

#[test]
fn ensure_ai_privacy_rejects_when_disabled() {
    let error = ensure_ai_privacy_enabled(&AppConfig::default())
        .expect_err("disabled AI privacy must be rejected");

    assert!(matches!(
        error,
        AppError::Validation { code, .. } if code == "AI_PRIVACY_DISABLED"
    ));
}

#[test]
fn ensure_ai_privacy_requires_notice_acknowledgement() {
    let mut config = AppConfig::default();
    config.llm.enabled = true;

    let error = ensure_ai_privacy_enabled(&config)
        .expect_err("unacknowledged AI privacy notice must be rejected");

    assert!(matches!(
        error,
        AppError::Validation { code, .. } if code == "AI_PRIVACY_NOTICE_REQUIRED"
    ));
}

#[test]
fn ensure_ai_privacy_allows_enabled_and_acknowledged() {
    let mut config = AppConfig::default();
    config.llm.enabled = true;
    config.llm.privacy_notice_acknowledged = true;

    ensure_ai_privacy_enabled(&config).expect("enabled and acknowledged AI privacy is allowed");
}
