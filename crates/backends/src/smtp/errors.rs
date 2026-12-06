use super::*;

pub(crate) fn smtp_setup_error(error: &SmtpError) -> AppError {
    AppError::Network {
        code: "SMTP_SETUP_FAILED".to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}

pub(crate) fn smtp_send_error(error: &SmtpError) -> AppError {
    // lettre 的 send_raw 不提供失败阶段。丢失、读不到或解析不了最后一条回复时，
    // DATA 有可能已经提交。只有明确的拒绝和本地设置错误能安全标为发送失败。
    let mut source = std::error::Error::source(error);
    let mut refused = false;
    while let Some(cause) = source {
        refused |= cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::ConnectionRefused);
        source = cause.source();
    }
    if !error.is_transient()
        && !error.is_permanent()
        && !error.is_client()
        && !error.is_tls()
        && !error.is_transport_shutdown()
        && !refused
    {
        return AppError::Network {
            code: "SMTP_SEND_UNKNOWN".to_owned(),
            message: error.to_string(),
            retryable: false,
        };
    }
    if error.is_permanent() {
        return AppError::Network {
            code: "SMTP_SEND_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        };
    }
    AppError::Network {
        code: "SMTP_SEND_FAILED".to_owned(),
        message: error.to_string(),
        retryable: true,
    }
}

pub(crate) fn unsupported_smtp_operation(code: &str) -> AppError {
    AppError::validation(code, "operation is unsupported by SMTP-only backend")
}
