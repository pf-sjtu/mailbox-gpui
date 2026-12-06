use super::*;

pub(crate) fn protocol_error(code: &str, message: impl Into<String>) -> AppError {
    AppError::Internal {
        code: code.to_owned(),
        message: message.into(),
        retryable: false,
    }
}

pub(crate) fn network_error(code: &str, message: impl Into<String>, retryable: bool) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.into(),
        retryable,
    }
}

pub(crate) fn auth_error(code: &str, message: impl Into<String>) -> AppError {
    AppError::Auth {
        code: code.to_owned(),
        message: message.into(),
        retryable: false,
    }
}
