// account/identity 子领域的 helper 函数，从 account.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn select_compose_identity(
    store: &MailboxStore,
    account_id: Uuid,
    identity_id: Option<&str>,
) -> Result<Identity, String> {
    let identities = store
        .list_identities(account_id)
        .map_err(|error| error.to_string())?;
    if let Some(identity_id) = identity_id {
        let identity_id = Uuid::parse_str(identity_id).map_err(|error| error.to_string())?;
        return identities
            .into_iter()
            .find(|identity| identity.id == identity_id)
            .ok_or_else(|| format!("identity not found: {identity_id}"));
    }
    identities
        .into_iter()
        .find(|identity| identity.is_default)
        .ok_or_else(|| format!("default identity not found for account {account_id}"))
}

pub(crate) fn apply_identity_signature(
    store: &MailboxStore,
    account_id: Uuid,
    identity: &Identity,
    mut draft: OutboundMessage,
) -> Result<OutboundMessage, String> {
    let Some(signature_id) = identity.signature_id else {
        return Ok(draft);
    };
    let signature = store
        .list_signatures(account_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|signature| signature.id == signature_id)
        .ok_or_else(|| format!("signature not found: {signature_id}"))?;
    let body = apply_signature_to_body(
        &draft.text_body,
        draft.html_body.as_deref(),
        Some(&signature),
    );
    draft.text_body = body.text_body;
    draft.html_body = body.html_body;
    Ok(draft)
}
