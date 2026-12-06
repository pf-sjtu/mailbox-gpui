use super::*;

/// 解析 Microsoft POX Autodiscover XML。
///
/// # Errors
///
/// 当 XML 无效、缺少 IMAP/POP3 收信或 SMTP 发信配置、或服务器字段不足时返回校验错误。
pub fn parse_microsoft_autodiscover(
    xml: &str,
    requested_email: &str,
) -> AppResult<ResolvedMailProviderConfig> {
    let document: MicrosoftAutodiscoverXml =
        quick_xml::de::from_str(xml).map_err(|error| AppError::Validation {
            code: "MICROSOFT_AUTODISCOVER_XML_INVALID".to_owned(),
            message: error.to_string(),
        })?;
    let account = document
        .response
        .account
        .ok_or_else(|| missing_microsoft_autodiscover_field("Account"))?;
    let incoming = account
        .protocols
        .iter()
        .find(|protocol| protocol.protocol_type.eq_ignore_ascii_case("IMAP"))
        .or_else(|| {
            account
                .protocols
                .iter()
                .find(|protocol| protocol.protocol_type.eq_ignore_ascii_case("POP3"))
        })
        .ok_or_else(|| missing_microsoft_autodiscover_field("Protocol[IMAP|POP3]"))?;
    let outgoing = account
        .protocols
        .iter()
        .find(|protocol| protocol.protocol_type.eq_ignore_ascii_case("SMTP"))
        .ok_or_else(|| missing_microsoft_autodiscover_field("Protocol[SMTP]"))?;
    let protocol = if incoming.protocol_type.eq_ignore_ascii_case("POP3") {
        ProtocolKind::Pop3Smtp
    } else {
        ProtocolKind::ImapSmtp
    };

    Ok(ResolvedMailProviderConfig {
        domain: http::email_domain(requested_email),
        protocol,
        incoming: microsoft_protocol_to_preset(incoming)?,
        outgoing: microsoft_protocol_to_preset(outgoing)?,
        auth_hint: "microsoft_autodiscover".to_owned(),
        auth_secret_label: None,
        auth_help_url: None,
        used_builtin_preset: false,
    })
}

/// 生成 Microsoft POX Autodiscover 探测 URL。
#[must_use]
pub fn microsoft_autodiscover_urls(domain: &str) -> [String; 1] {
    let domain = domain.trim().to_ascii_lowercase();
    [format!(
        "https://autodiscover.{domain}/autodiscover/autodiscover.xml"
    )]
}

/// 通过 HTTP 获取并解析 Microsoft POX Autodiscover。
///
/// # Errors
///
/// 当 HTTP 客户端创建失败、请求失败、响应非成功状态或 XML 解析失败时返回错误。
pub async fn fetch_microsoft_autodiscover(
    requested_email: &str,
    timeout: Duration,
) -> AppResult<ResolvedMailProviderConfig> {
    let domain = http::email_domain(requested_email);
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|error| AppError::Network {
            code: "MICROSOFT_AUTODISCOVER_CLIENT_BUILD_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
    let request_xml = microsoft_autodiscover_request_xml(requested_email);

    let mut last_error = None;
    for url in microsoft_autodiscover_urls(&domain) {
        match post_text(&client, &url, &request_xml).await {
            Ok(text) => return parse_microsoft_autodiscover(&text, requested_email),
            Err(error) => last_error = Some(error),
        }
    }

    Err(last_error.unwrap_or_else(|| AppError::Network {
        code: "MICROSOFT_AUTODISCOVER_NOT_FOUND".to_owned(),
        message: format!("no Microsoft Autodiscover endpoint found for {domain}"),
        retryable: true,
    }))
}

pub(crate) fn microsoft_protocol_to_preset(
    protocol: &MicrosoftAutodiscoverProtocolXml,
) -> AppResult<MailServerPreset> {
    let host = protocol
        .server
        .as_ref()
        .filter(|server| !server.trim().is_empty())
        .ok_or_else(|| missing_microsoft_autodiscover_field("Server"))?;
    let port = protocol
        .port
        .ok_or_else(|| missing_microsoft_autodiscover_field("Port"))?;
    Ok(MailServerPreset {
        host: host.trim().to_owned(),
        port,
        security: microsoft_protocol_security(protocol, port),
    })
}

pub(crate) fn microsoft_protocol_security(
    protocol: &MicrosoftAutodiscoverProtocolXml,
    port: u16,
) -> SocketSecurity {
    if protocol
        .ssl
        .as_deref()
        .is_some_and(|value| matches!(value.trim(), "on" | "true" | "1" | "ON" | "TRUE"))
        || matches!(port, 993 | 995 | 465)
    {
        SocketSecurity::Ssl
    } else {
        SocketSecurity::Starttls
    }
}

pub(crate) fn microsoft_autodiscover_request_xml(email: &str) -> String {
    format!(
        r#"<Autodiscover xmlns="http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006">
  <Request>
    <EMailAddress>{}</EMailAddress>
    <AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema>
  </Request>
</Autodiscover>"#,
        xml_escape(email)
    )
}

pub(crate) fn missing_microsoft_autodiscover_field(field: &str) -> AppError {
    AppError::Validation {
        code: "MICROSOFT_AUTODISCOVER_XML_INCOMPLETE".to_owned(),
        message: format!("Microsoft Autodiscover XML missing required {field}"),
    }
}
