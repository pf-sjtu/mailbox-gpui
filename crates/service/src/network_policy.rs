//! 应用服务和桌面宿主共用的网络派发边界。

use mailbox_core::AppResult;

/// 检查当前构建是否允许派发网络或打开远程链接。
///
/// # Errors
/// 采集构建返回 `UI_HARNESS_NETWORK_DISABLED`。
#[allow(clippy::unnecessary_wraps)]
pub fn require_network_access() -> AppResult<()> {
    #[cfg(feature = "ui-harness")]
    return Err(mailbox_core::AppError::validation(
        "UI_HARNESS_NETWORK_DISABLED",
        "UI capture runs offline",
    ));
    #[cfg(not(feature = "ui-harness"))]
    Ok(())
}

pub(crate) fn require_network_access_str() -> Result<(), String> {
    require_network_access().map_err(|error| error.to_string())
}

#[cfg(all(test, feature = "ui-harness"))]
mod tests {
    use mailbox_core::{MailServerPreset, SocketSecurity};
    use std::{net::TcpListener, time::Duration};

    #[tokio::test]
    async fn capture_rejects_real_service_dispatch_before_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let preset = MailServerPreset {
            host: address.ip().to_string(),
            port: address.port(),
            security: SocketSecurity::Starttls,
        };
        let error = crate::protocol_probe::validate_smtp_login(
            &preset,
            "fixture",
            "fixture",
            Duration::from_millis(100),
        )
        .unwrap_err();
        assert!(error.to_string().contains("UI_HARNESS_NETWORK_DISABLED"));
        let account_id = uuid::Uuid::nil().to_string();
        let error = crate::account::account_validate_prepared(
            crate::dtos::AccountValidatePreparedRequestDto {
                account_id,
                username: "fixture".to_owned(),
                smtp_username: None,
                imap_secret: "fixture".to_owned(),
                smtp_secret: None,
                validate_smtp: Some(true),
            },
        )
        .await
        .err()
        .unwrap();
        assert!(error.contains("UI_HARNESS_NETWORK_DISABLED"));
        let base_url = format!("http://{address}");
        let request = serde_json::from_value(serde_json::json!({
            "enabled": true, "base_url": base_url, "model": "fixture",
            "max_tokens": 32, "temperature": "0", "timeout_secs": 1,
            "summarize_max_input_chars": 100,
        }))
        .unwrap();
        let error = crate::ai::llm_config_test(request).await.err().unwrap();
        assert!(error.contains("UI_HARNESS_NETWORK_DISABLED"));
        let error = crate::tempmail::temp_mail_network_client(base_url)
            .err()
            .unwrap();
        assert!(error.contains("UI_HARNESS_NETWORK_DISABLED"));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
