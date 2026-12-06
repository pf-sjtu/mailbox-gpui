use super::*;

/// Exchange/EWS 发送准备：解析端点与凭据并构建 RFC822（不含网络）。
pub(crate) struct EwsSendPrepared {
    pub(crate) endpoint: String,
    pub(crate) auth: mailbox_backends::EwsAuth,
    pub(crate) mime: Vec<u8>,
    pub(crate) message_id: String,
}

pub(crate) fn ews_send_prepare(
    store: &MailboxStore,
    account: &Account,
    draft: &OutboundMessage,
    message_id: Option<&str>,
) -> Result<EwsSendPrepared, String> {
    if account.protocol != ProtocolKind::Exchange {
        return Err(format!(
            "账户 {} 不是 Exchange，不能走 EWS 发送",
            account.email
        ));
    }
    let (endpoint, username) = crate::ews_sync::resolve_ews_endpoint_and_user_pub(store, account)?;
    let auth = crate::ews_sync::ews_auth_for_account(account, username)?;
    let message_id =
        message_id.map_or_else(mailbox_backends::generate_rfc822_message_id, str::to_owned);
    let mime = build_mime_message_with_id(draft, &message_id).map_err(|error| error.to_string())?;
    Ok(EwsSendPrepared {
        endpoint,
        auth,
        mime,
        message_id,
    })
}

/// Exchange/EWS 发送：`CreateItem SendAndSaveCopy` + RFC822 MIME（含附件）。
pub(crate) async fn ews_send_prepared(prepared: EwsSendPrepared) -> Result<String, String> {
    crate::network_policy::require_network_access_str()?;
    let EwsSendPrepared {
        endpoint,
        auth,
        mime,
        message_id,
    } = prepared;
    crate::platform::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let result = runtime.block_on(async {
            let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint))
                .map_err(|error| error.to_string())?;
            client
                .send_rfc822(&auth, &mime)
                .await
                .map_err(|error| error.to_string())
        });
        runtime.shutdown_timeout(Duration::from_secs(2));
        result
    })
    .await
    .map_err(|error| error.to_string())??;
    Ok(message_id)
}
