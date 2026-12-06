use super::*;

pub(crate) fn parse_api_url(value: &str) -> AppResult<Url> {
    Url::parse(value)
        .map_err(|error| AppError::validation("JMAP_API_URL_INVALID", format!("{value}: {error}")))
}

pub(crate) fn unsupported_jmap_operation(code: &str) -> AppError {
    AppError::validation(
        code,
        "operation is not wired by the current JMAP backend stage",
    )
}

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
