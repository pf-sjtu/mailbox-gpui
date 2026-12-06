use super::*;

pub(crate) fn protocol_error(code: &str, message: impl Into<String>) -> AppError {
    AppError::Internal {
        code: code.to_owned(),
        message: message.into(),
        retryable: false,
    }
}

pub(crate) fn internal_error(code: &str, message: impl Into<String>) -> AppError {
    protocol_error(code, message)
}

pub(crate) fn network_error(code: &str, message: impl Into<String>, retryable: bool) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.into(),
        retryable,
    }
}
