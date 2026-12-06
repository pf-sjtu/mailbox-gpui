use super::{account, isolated_profile, request};
use mailbox_core::ProtocolKind;
use mailbox_service::crypto;
use mailbox_storage::MailboxStore;
use serde_json::json;

#[test]
fn recipient_capability_requires_a_current_trusted_key_for_that_account() {
    let Some(paths) = isolated_profile(
        "crypto::recipient_capability_requires_a_current_trusted_key_for_that_account",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "crypto@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "other-crypto@example.test", ProtocolKind::ImapSmtp);
    let put = |kind, fingerprint: &str, expiry: Option<i64>| {
        crypto::crypto_key_upsert(request(json!({
            "account_id": owner.id, "email": "receiver@example.test", "kind": kind,
            "fingerprint": fingerprint, "not_after_epoch_secs": expiry, "can_encrypt": true,
        })))
    };
    assert!(put("invalid", "BAD", None).is_err());
    let current = put("pgp_public_key", "AAAAAAAA11111111", None).unwrap();
    let expired = put("pgp_public_key", "AAAAAAAA22222222", Some(1)).unwrap();
    let trust = |id: &str, level| {
        crypto::crypto_key_set_trust(request(json!({
            "key_id": id, "trust_level": level,
        })))
    };
    let capable = |id| {
        crypto::recipient_crypto_capability(request(json!({
            "account_id": id, "email": " Receiver@Example.test ",
        })))
        .unwrap()
    };
    assert_eq!(current.trust_level, "unverified");
    assert!(capable(owner.id).is_none());
    trust(&expired.key_id, "trusted").unwrap();
    assert!(capable(owner.id).is_none());
    assert!(trust(&current.key_id, "invalid").is_err());
    trust(&current.key_id, "trusted").unwrap();
    assert_eq!(capable(owner.id).unwrap().key_id, current.key_id);
    assert!(capable(other.id).is_none());
    trust(&current.key_id, "distrusted").unwrap();
    assert!(capable(owner.id).is_none());
    let listed = crypto::crypto_key_list(request(json!({"account_id": owner.id}))).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .any(|key| key.key_id == current.key_id && key.trust_level == "distrusted")
    );
}

#[test]
fn security_scan_reports_blocked_remote_pixel_and_disguised_link() {
    let report = crypto::mail_security_scan(request(json!({"html": concat!(
        "<img src=\"https://relay.example.test/p.gif\" width=\"1\" height=\"1\">",
        "<a href=\"https://secure.example.test/login\">https://bank.example.test/login</a>",
    )})));
    assert_eq!(report.tracking_pixel_count, 1);
    assert_eq!(report.remote_resources.len(), 1);
    assert!(report.remote_resources[0].tracking_pixel && report.remote_resources[0].blocked);
    assert_eq!(report.suspicious_links.len(), 1);
    assert_eq!(
        report.suspicious_links[0].target_host.as_deref(),
        Some("secure.example.test")
    );
    assert!(report.has_phishing_risk);
}
