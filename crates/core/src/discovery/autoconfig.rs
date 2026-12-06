use super::*;

/// 解析 Mozilla autoconfig XML。
///
/// # Errors
///
/// 当 XML 无效、缺少 IMAP/POP3 收信或 SMTP 发信配置、或 socket 类型不支持时返回校验错误。
pub fn parse_mozilla_autoconfig(
    xml: &str,
    requested_email: &str,
) -> AppResult<ResolvedMailProviderConfig> {
    let document: ClientConfigXml =
        quick_xml::de::from_str(xml).map_err(|error| AppError::Validation {
            code: "AUTOCONFIG_XML_INVALID".to_owned(),
            message: error.to_string(),
        })?;
    let provider = document.email_provider;
    let incoming = provider
        .incoming_servers
        .iter()
        .find(|server| server.server_type == "imap")
        .or_else(|| {
            provider
                .incoming_servers
                .iter()
                .find(|server| server.server_type == "pop3")
        })
        .ok_or_else(|| missing_autoconfig_field("incomingServer"))?;
    let outgoing = provider
        .outgoing_servers
        .iter()
        .find(|server| server.server_type == "smtp")
        .ok_or_else(|| missing_autoconfig_field("outgoingServer"))?;
    let protocol = if incoming.server_type == "pop3" {
        ProtocolKind::Pop3Smtp
    } else {
        ProtocolKind::ImapSmtp
    };
    let domain = provider
        .domains
        .first()
        .cloned()
        .unwrap_or_else(|| http::email_domain(requested_email));

    Ok(ResolvedMailProviderConfig {
        domain,
        protocol,
        incoming: xml_server_to_preset(incoming)?,
        outgoing: xml_server_to_preset(outgoing)?,
        auth_hint: incoming
            .authentication
            .clone()
            .unwrap_or_else(|| "autoconfig".to_owned()),
        auth_secret_label: None,
        auth_help_url: None,
        used_builtin_preset: false,
    })
}

/// 生成 Mozilla autoconfig 探测 URL。
#[must_use]
pub fn mozilla_autoconfig_urls(domain: &str) -> [String; 2] {
    let domain = domain.trim().to_ascii_lowercase();
    [
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
        format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
    ]
}

/// 通过 HTTP 获取并解析 Mozilla autoconfig。
///
/// # Errors
///
/// 当 HTTP 客户端创建失败、全部候选 URL 请求失败、响应非成功状态或 XML 解析失败时返回错误。
pub async fn fetch_mozilla_autoconfig(
    requested_email: &str,
    timeout: Duration,
) -> AppResult<ResolvedMailProviderConfig> {
    let domain = http::email_domain(requested_email);
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|error| AppError::Network {
            code: "AUTOCONFIG_CLIENT_BUILD_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;

    let mut last_error = None;
    for url in mozilla_autoconfig_urls(&domain) {
        match fetch_text(&client, &url).await {
            Ok(text) => return parse_mozilla_autoconfig(&text, requested_email),
            Err(error) => last_error = Some(error),
        }
    }

    Err(last_error.unwrap_or_else(|| AppError::Network {
        code: "AUTOCONFIG_NOT_FOUND".to_owned(),
        message: format!("no autoconfig endpoint found for {domain}"),
        retryable: true,
    }))
}

pub(crate) fn xml_server_to_preset(server: &ServerXml) -> AppResult<MailServerPreset> {
    Ok(MailServerPreset {
        host: server.hostname.clone(),
        port: server.port,
        security: socket_type_to_security(&server.socket_type)?,
    })
}

pub(crate) fn missing_autoconfig_field(field: &str) -> AppError {
    AppError::Validation {
        code: "AUTOCONFIG_XML_INCOMPLETE".to_owned(),
        message: format!("autoconfig XML missing required {field}"),
    }
}
