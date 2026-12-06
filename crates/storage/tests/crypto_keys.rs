//! S/MIME 与 `OpenPGP` 密钥元数据、信任状态和收件人能力测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, CryptoKeyKind, CryptoKeyRecord, CryptoTrustLevel,
    ProtocolKind,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn stores_crypto_key_metadata_and_updates_trust() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let key = crypto_key(account.id, "alice@example.com", CryptoKeyKind::PgpPublicKey);

    store.upsert_crypto_key(&key).expect("crypto key upserts");
    store
        .update_crypto_key_trust(key.id, CryptoTrustLevel::Trusted)
        .expect("trust updates");

    let keys = store
        .list_crypto_keys(account.id)
        .expect("crypto keys list");
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].id, key.id);
    assert_eq!(keys[0].kind, CryptoKeyKind::PgpPublicKey);
    assert_eq!(keys[0].trust_level, CryptoTrustLevel::Trusted);
    assert!(keys[0].can_encrypt);
    assert!(!keys[0].has_private_key);
}

#[test]
fn recipient_encryption_capability_requires_trusted_encrypt_key() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let mut key = crypto_key(
        account.id,
        "Alice@Example.com",
        CryptoKeyKind::SmimeCertificate,
    );
    key.trust_level = CryptoTrustLevel::Trusted;
    store.upsert_crypto_key(&key).expect("crypto key upserts");

    let capability = store
        .recipient_crypto_capability(account.id, "alice@example.com")
        .expect("recipient capability checks")
        .expect("trusted encryption key is usable");
    assert_eq!(capability.id, key.id);

    store
        .update_crypto_key_trust(key.id, CryptoTrustLevel::Distrusted)
        .expect("trust updates");
    assert!(
        store
            .recipient_crypto_capability(account.id, "alice@example.com")
            .expect("recipient capability checks")
            .is_none()
    );
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

fn crypto_key(account_id: Uuid, email: &str, kind: CryptoKeyKind) -> CryptoKeyRecord {
    CryptoKeyRecord {
        id: Uuid::new_v4(),
        account_id,
        identity_id: None,
        contact_id: None,
        email: email.to_owned(),
        kind,
        fingerprint: "0123456789ABCDEF".to_owned(),
        display_name: Some("Alice".to_owned()),
        not_before_epoch_secs: None,
        not_after_epoch_secs: None,
        can_sign: false,
        can_encrypt: true,
        has_private_key: false,
        trust_level: CryptoTrustLevel::Unverified,
        public_material_ref: Some("blob://public-key".to_owned()),
        private_material_ref: None,
        rev: 1,
    }
}
