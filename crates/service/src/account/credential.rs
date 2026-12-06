// account/credential 子领域的 helper 函数，从 account.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn account_credential_kinds() -> &'static [CredentialKind] {
    &ACCOUNT_CREDENTIAL_KINDS
}

#[allow(dead_code)]
pub(crate) fn delete_account_credentials(account_id: Uuid) -> Result<Vec<String>, String> {
    let secrets = AppSecretStore;
    delete_account_credentials_with_store(&secrets, account_id)
}

pub(crate) fn delete_account_credentials_with_store(
    secrets: &impl SecretStore,
    account_id: Uuid,
) -> Result<Vec<String>, String> {
    let (removed, errors) = delete_account_credentials_best_effort(secrets, account_id);
    if errors.is_empty() {
        Ok(removed)
    } else {
        Err(errors.join("; "))
    }
}

pub(crate) fn delete_account_credentials_best_effort(
    secrets: &impl SecretStore,
    account_id: Uuid,
) -> (Vec<String>, Vec<String>) {
    let mut removed = Vec::new();
    let mut errors = Vec::new();
    for kind in account_credential_kinds() {
        let kind = *kind;
        let target = CredentialTarget::new(account_id, kind);
        match secrets.delete_secret(&target) {
            Ok(true) => removed.push(kind.as_target_part().to_owned()),
            Ok(false) => {}
            Err(error) => errors.push(format!("{}: {}", kind.as_target_part(), error)),
        }
    }
    (removed, errors)
}
