use super::*;

pub(crate) fn temp_address_domain(address: &str) -> String {
    address
        .split_once('@')
        .map_or_else(String::new, |(_, domain)| domain.to_owned())
}

pub(crate) fn temp_mail_account_dto(account: mailbox_core::Account) -> TempMailAddressDto {
    let label = (account.display_name != account.email).then_some(account.display_name);
    let has_jwt = AppSecretStore
        .get_secret(&CredentialTarget::new(
            account.id,
            CredentialKind::TempEmailJwt,
        ))
        .ok()
        .flatten()
        .is_some();
    TempMailAddressDto {
        id: account.id.to_string(),
        domain: temp_address_domain(&account.email),
        address: account.email,
        remote_id: None,
        label,
        created_epoch_secs: 0,
        include_in_unified: false,
        status: if has_jwt { "imported" } else { "needs_auth" }.to_owned(),
        unread_count: 0,
        last_polled_at: None,
        mail_count: 0,
        send_count: 0,
        latest_mail: None,
    }
}

pub(crate) fn admin_temp_address_id(address: &str) -> Uuid {
    let address = address.trim().to_ascii_lowercase();
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("mailbox:cloudflare-temp-email:admin-address:{address}").as_bytes(),
    )
}

pub(crate) fn temp_identity_id(account_id: Uuid) -> Uuid {
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("mailbox:cloudflare-temp-email:identity:{account_id}").as_bytes(),
    )
}

/// 将 Admin 地址行映射为 UI DTO（不写库）。
pub(crate) fn map_admin_address_dto(
    remote: &mailbox_backends::tempmail::TempMailAdminAddress,
    pinned_emails: &HashSet<String>,
    local_by_email: &HashMap<String, mailbox_core::TempMailLocalAddress>,
) -> TempMailAddressDto {
    let key = remote.address.to_ascii_lowercase();
    let local = local_by_email.get(&key);
    let id = local.map_or_else(|| admin_temp_address_id(&remote.address), |item| item.id);
    let status = if pinned_emails.contains(&key) {
        "pinned".to_owned()
    } else if local.is_some() {
        "active".to_owned()
    } else {
        "cloud_only".to_owned()
    };
    TempMailAddressDto {
        id: id.to_string(),
        address: remote.address.clone(),
        domain: temp_address_domain(&remote.address),
        remote_id: Some(remote.id),
        label: local.and_then(|item| item.label.clone()),
        created_epoch_secs: local.map_or(0, |item| item.created_epoch_secs),
        include_in_unified: false,
        status,
        unread_count: remote.mail_count,
        last_polled_at: None,
        mail_count: remote.mail_count,
        send_count: remote.send_count,
        latest_mail: None,
    }
}
