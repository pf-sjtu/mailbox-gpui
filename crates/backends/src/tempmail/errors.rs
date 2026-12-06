use super::*;

pub(crate) fn network_error(code: &str, message: impl Into<String>, retryable: bool) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.into(),
        retryable,
    }
}
