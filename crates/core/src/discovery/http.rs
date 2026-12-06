use super::*;

pub(crate) async fn fetch_text(client: &reqwest::Client, url: &str) -> AppResult<String> {
    let response = client
        .get(url)
        .header("Accept", "application/xml,text/xml,*/*")
        .send()
        .await
        .map_err(|error| AppError::Network {
            code: "AUTOCONFIG_HTTP_FAILED".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::Network {
            code: "AUTOCONFIG_HTTP_STATUS".to_owned(),
            message: format!("{url} returned HTTP {status}"),
            retryable: status.is_server_error(),
        });
    }
    response.text().await.map_err(|error| AppError::Network {
        code: "AUTOCONFIG_HTTP_BODY_FAILED".to_owned(),
        message: error.to_string(),
        retryable: true,
    })
}

pub(crate) async fn post_text(
    client: &reqwest::Client,
    url: &str,
    body: &str,
) -> AppResult<String> {
    let response = client
        .post(url)
        .header("Accept", "application/xml,text/xml,*/*")
        .header("Content-Type", "text/xml; charset=utf-8")
        .body(body.to_owned())
        .send()
        .await
        .map_err(|error| AppError::Network {
            code: "MICROSOFT_AUTODISCOVER_HTTP_FAILED".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::Network {
            code: "MICROSOFT_AUTODISCOVER_HTTP_STATUS".to_owned(),
            message: format!("{url} returned HTTP {status}"),
            retryable: status.is_server_error(),
        });
    }
    response.text().await.map_err(|error| AppError::Network {
        code: "MICROSOFT_AUTODISCOVER_HTTP_BODY_FAILED".to_owned(),
        message: error.to_string(),
        retryable: true,
    })
}

pub(crate) fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(crate) fn socket_type_to_security(value: &str) -> AppResult<SocketSecurity> {
    match value.trim().to_ascii_uppercase().as_str() {
        "SSL" | "TLS" => Ok(SocketSecurity::Ssl),
        "STARTTLS" => Ok(SocketSecurity::Starttls),
        other => Err(AppError::Validation {
            code: "AUTOCONFIG_SOCKET_UNSUPPORTED".to_owned(),
            message: format!("unsupported autoconfig socketType: {other}"),
        }),
    }
}

pub(crate) fn email_domain(email: &str) -> String {
    normalize_domain(email)
}
