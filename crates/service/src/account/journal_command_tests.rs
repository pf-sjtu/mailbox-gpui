use super::*;
use crate::tests::{account_for_test, folder_for_test, message_for_test, profile};

#[tokio::test]
async fn pending_oauth_abort_preserves_existing_account_and_returns_a_minimal_receipt() {
    let Some(paths) = profile::isolated_profile(
        "account::journal_commands::tests::pending_oauth_abort_preserves_existing_account_and_returns_a_minimal_receipt",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let mut account = account_for_test("onboarding-fixture@example.test");
    account.auth_type = AuthType::OAuth2;
    store.insert_account(&account).unwrap();
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).unwrap();
    let mail = message_for_test(account.id, inbox.id, "Existing synthetic mail");
    store.insert_message_envelope(&mail).unwrap();
    let credential = CredentialTarget::new(account.id, CredentialKind::OAuthRefresh);
    let original = "synthetic-refresh-fixture";
    AppSecretStore.set_secret(&credential, original).unwrap();
    assert!(account_onboarding_list().unwrap().is_empty());
    let intent = journal::begin_oauth_onboarding(account.id).unwrap();
    std::fs::write(io::directory(&paths).join("unrelated.txt"), b"ignore").unwrap();
    std::fs::write(io::directory(&paths).join("not-an-intent.json"), b"ignore").unwrap();
    let pending = account_onboarding_list().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].account_id, account.id.to_string());
    assert_eq!(pending[0].intent_id, intent.to_string());
    assert_eq!(pending[0].phase, "oauth_network");
    assert!(!pending[0].can_resume);
    assert!(pending[0].can_abort);
    let req = |id: Uuid| AccountOnboardingRequestDto {
        account_id: account.id.to_string(),
        intent_id: id.to_string(),
    };
    assert!(account_onboarding_resume(req(intent)).await.is_err());
    assert!(account_onboarding_abort(req(Uuid::new_v4())).await.is_err());
    let aborted = account_onboarding_abort(req(intent)).await.unwrap();
    assert_eq!(aborted.phase, "aborted_recoverable");
    assert_eq!(aborted.kind, "oauth");
    assert!(!aborted.can_resume && !aborted.can_abort);
    assert!(account_onboarding_list().unwrap().is_empty());
    let repeated = account_onboarding_resume(req(intent)).await.unwrap();
    assert_eq!(repeated.phase, aborted.phase);
    assert_eq!(repeated.intent_id, aborted.intent_id);
    let dto = serde_json::to_string(&repeated).unwrap();
    assert!(!dto.contains(original) && !dto.contains(&account.email));
    assert_eq!(
        AppSecretStore.get_secret(&credential).unwrap().as_deref(),
        Some(original)
    );
    assert_eq!(store.account_by_id(account.id).unwrap(), Some(account));
    assert_eq!(store.message_envelope(mail.id).unwrap().folder_id, inbox.id);
}
