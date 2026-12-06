use super::*;

/// 构建 RFC 5322/MIME raw message。
///
/// Bcc 只进入 SMTP envelope，不写入邮件头。
///
/// # Errors
///
/// 当发件人或收件人非法，或 MIME 构建失败时返回错误。
pub fn build_mime_message(draft: &OutboundMessage) -> AppResult<Vec<u8>> {
    build_mime_message_with_id(draft, &generate_rfc822_message_id())
}

/// 构建指定 RFC Message-ID 的 RFC 5322/MIME raw message。
///
/// # Errors
///
/// 当草稿非法或 MIME 构建失败时返回错误。
pub fn build_mime_message_with_id(draft: &OutboundMessage, message_id: &str) -> AppResult<Vec<u8>> {
    validate_outbound_message(draft)?;
    // mail-builder 的 message_id() 会自行补一对尖括号；传入需去掉规范形式的 `<>`，
    // 否则生成 `<<id>>` 违反 RFC 5322。
    let message_id_inner = message_id
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>');
    let mut builder = MessageBuilder::new()
        .from(address_pair(&draft.from))
        .to(address_pairs(&draft.to))
        .subject(draft.subject.as_str())
        .message_id(message_id_inner);
    if draft.request_read_receipt {
        builder = builder.header(
            "Disposition-Notification-To",
            Text::new(draft.from.address.as_str()),
        );
    }
    for (name, value) in &draft.extra_headers {
        builder = builder.header(name.as_str(), Text::new(value.as_str()));
    }
    if !draft.cc.is_empty() {
        builder = builder.cc(address_pairs(&draft.cc));
    }
    builder = if let Some(html_body) = draft.html_body.as_deref() {
        builder
            .text_body(draft.text_body.as_str())
            .html_body(html_body)
    } else {
        builder.text_body(draft.text_body.as_str())
    };
    for attachment in &draft.attachments {
        builder = builder.attachment(
            attachment.mime_type.as_str(),
            attachment.filename.as_str(),
            attachment.content.as_slice(),
        );
    }
    let mut raw = Vec::new();
    builder
        .write_to(&mut raw)
        .map_err(|error| AppError::Internal {
            code: "MIME_BUILD_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
    Ok(raw)
}

pub(crate) fn validate_outbound_message(draft: &OutboundMessage) -> AppResult<()> {
    if draft.to.is_empty() && draft.cc.is_empty() && draft.bcc.is_empty() {
        return Err(AppError::validation(
            "SMTP_RECIPIENTS_EMPTY",
            "outbound message must have at least one recipient",
        ));
    }
    parse_address(&draft.from.address)?;
    for address in draft
        .to
        .iter()
        .chain(draft.cc.iter())
        .chain(draft.bcc.iter())
    {
        parse_address(&address.address)?;
    }
    Ok(())
}

pub(crate) fn address_pair(address: &EmailAddress) -> (&str, &str) {
    (
        address.display_name.as_deref().unwrap_or_default(),
        address.address.as_str(),
    )
}

pub(crate) fn address_pairs(addresses: &[EmailAddress]) -> Vec<(&str, &str)> {
    addresses.iter().map(address_pair).collect()
}

pub(crate) fn parse_address(address: &str) -> AppResult<Address> {
    address.parse::<Address>().map_err(|error| {
        AppError::validation("EMAIL_ADDRESS_INVALID", format!("{address}: {error}"))
    })
}

/// 生成本地稳定形态的 RFC 5322 `Message-ID`（含尖括号）。
#[must_use]
pub fn generate_rfc822_message_id() -> String {
    format!("<{}@mailbox.local>", Uuid::new_v4())
}
