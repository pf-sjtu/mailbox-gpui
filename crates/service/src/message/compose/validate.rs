use super::*;

pub(crate) fn require_account_send_enabled(
    store: &MailboxStore,
    account: &Account,
) -> Result<(), String> {
    if store
        .is_account_receive_only(account.id)
        .map_err(|error| error.to_string())?
    {
        return Err("SMTP_DISABLED: 账户目前仅收信，请重新验证发件服务器后再发送。".to_owned());
    }
    Ok(())
}

pub(crate) fn format_validation_error(error: &AppError, auth_hint: &str) -> String {
    if matches!(error, AppError::Auth { .. }) && auth_hint == "app_password" {
        format!("{error}; 该服务商需要填写授权码/客户端授权密码，而不是网页登录密码")
    } else {
        error.to_string()
    }
}

pub(crate) fn validate_direct_attachment_policy(
    draft: &OutboundMessage,
    policy: LargeAttachmentPolicy,
) -> Result<(), AppError> {
    let attachment_sizes = draft
        .attachments
        .iter()
        .map(|attachment| attachment.content.len() as u64);
    match policy.evaluate(attachment_sizes) {
        LargeAttachmentDecision::Direct | LargeAttachmentDecision::Warn { .. } => Ok(()),
        LargeAttachmentDecision::Block { total_bytes } => Err(AppError::validation(
            "LARGE_ATTACHMENT_TRANSFER_REQUIRED",
            format!(
                "attachment total size {total_bytes} bytes exceeds direct send limit; large attachment transfer is not configured"
            ),
        )),
    }
}

pub(crate) fn compose_policy_allows_recipients(
    account: &Account,
    config: &AppConfig,
    draft: &OutboundMessage,
) -> Result<(), String> {
    // 只读策略仅来自 settings.json 的 account_policies，无写死邮箱。
    let Some(policy) = account_policy_for(account, config) else {
        return Ok(());
    };
    if !policy.read_only || policy.allow_write_tests {
        return Ok(());
    }
    if policy.allow_self_send_tests && all_recipients_are_self(account, draft) {
        return Ok(());
    }
    Err(format!(
        "account {} is read-only; external compose_send is blocked by account_policies",
        account.email
    ))
}

// 注：select_compose_identity / apply_identity_signature 定义在 account.rs（identity 领域），
// 通过 crate root 的 glob re-export 可达，此处不再重复定义。

/// 发送前统一校验：立即发送、排程创建与后台执行共用同一口径。
/// 覆盖账户 active 状态、协议可撰写、直发附件总大小上限与收件人策略；
/// 任一失败必须在调用 SMTP/EWS/发送替身之前返回。
pub(crate) fn preflight_compose_send(
    account: &Account,
    config: &AppConfig,
    draft: &OutboundMessage,
) -> Result<(), String> {
    if account.status != AccountStatus::Active {
        return Err(format!("account {} is not active", account.email));
    }
    require_smtp_compose_account(account)?;
    mailbox_backends::smtp::validate_smtp_envelope(draft).map_err(|error| error.to_string())?;
    validate_direct_attachment_policy(draft, LargeAttachmentPolicy::default())
        .map_err(|error| error.to_string())?;
    compose_policy_allows_recipients(account, config, draft)
}

pub(crate) fn sent_snippet(text_body: &str) -> String {
    text_body.chars().take(160).collect()
}
