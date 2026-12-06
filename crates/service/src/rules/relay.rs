// rules/relay 子领域的 helper 函数，从 rules.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 加载转发/回复源：信封、正文文本与本账户发信身份地址。
pub(crate) fn load_relay_source(
    account_id: Uuid,
    message_id: Uuid,
) -> Result<
    (
        mailbox_core::MessageEnvelope,
        String,
        mailbox_core::EmailAddress,
    ),
    String,
> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
    let mut envelope = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?;
    if envelope.account_id != account_id {
        return Err("RELAY_SOURCE_ACCOUNT_MISMATCH".to_owned());
    }
    envelope.rfc_message_id = store
        .message_reply_reference(message_id)
        .map_err(|error| error.to_string())?
        .0;
    let body = match store
        .message_body_ref(message_id)
        .map_err(|error| error.to_string())?
    {
        Some(body_ref) => {
            let bytes = blobs.read(&body_ref).map_err(|error| error.to_string())?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        None => envelope.snippet.clone(),
    };
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    let from = mailbox_core::EmailAddress {
        display_name: Some(account.display_name.clone()),
        address: account.email.clone(),
    };
    Ok((envelope, body, from))
}
