use super::*;

/// 将主撰写器请求转发到临时邮箱 HTTP 发送通道。
pub(crate) async fn compose_send_via_temp_mail(
    account_id: Uuid,
    account: &Account,
    request: ComposeSendRequestDto,
) -> Result<ComposeSendDto, String> {
    if !request.attachments.is_empty() {
        return Err("临时邮箱发送暂不支持附件，请移除附件后重试。".to_owned());
    }
    if request.to.is_empty() {
        return Err("请填写收件人。".to_owned());
    }
    if request.to.len() > 1 || !request.cc.is_empty() || !request.bcc.is_empty() {
        return Err("临时邮箱通道仅支持单个收件人，不支持抄送/密送。".to_owned());
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let to = &request.to[0];
    let policy_draft = OutboundMessage {
        from: EmailAddress {
            display_name: None,
            address: account.email.clone(),
        },
        to: vec![EmailAddress {
            display_name: to.display_name.clone(),
            address: to.address.clone(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: request.subject.clone(),
        text_body: request.text_body.clone(),
        html_body: request.html_body.clone(),
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: Vec::new(),
    };
    compose_policy_allows_recipients(account, &config, &policy_draft)?;
    let content = request
        .html_body
        .clone()
        .filter(|html| !html.trim().is_empty())
        .unwrap_or_else(|| request.text_body.clone());
    let is_html = request
        .html_body
        .as_ref()
        .is_some_and(|html| !html.trim().is_empty());
    let result = crate::temp_mail_send(TempMailSendRequestDto {
        send_intent_id: request.send_intent_id,
        confirm_previous_not_sent: request.confirm_previous_not_sent,
        check_intent_only: request.check_intent_only,
        temp_address_id: account_id.to_string(),
        worker_base_url: None,
        from_name: {
            let name = account.display_name.trim();
            if name.is_empty() || name == account.email {
                None
            } else {
                Some(name.to_owned())
            }
        },
        to_name: to.display_name.clone(),
        to_mail: to.address.clone(),
        subject: if request.subject.trim().is_empty() {
            "(无主题)".to_owned()
        } else {
            request.subject
        },
        is_html,
        content,
    })
    .await?;
    let message_id = result
        .message
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| format!("temp-mail-send:{}", result.status));
    Ok(ComposeSendDto {
        receipt_id: None,
        message_id,
        saved_sent_message_id: None,
        sent_copy_error: None,
    })
}
