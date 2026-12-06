//! core 统一错误类型。

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// mailbox 内部统一结果类型。
pub type AppResult<T> = Result<T, AppError>;

/// 跨 core、后端和 IPC 边界传递的稳定错误结构。
#[derive(Debug, Clone, Error, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "category", rename_all = "snake_case")]
pub enum AppError {
    /// 网络连接、代理或超时问题。
    #[error("network error {code}: {message}")]
    Network {
        /// 稳定错误码。
        code: String,
        /// 面向用户或日志的简短说明。
        message: String,
        /// 是否可自动重试。
        retryable: bool,
    },
    /// 鉴权、token 或凭据问题。
    #[error("auth error {code}: {message}")]
    Auth {
        /// 稳定错误码。
        code: String,
        /// 面向用户或日志的简短说明。
        message: String,
        /// 是否可自动重试。
        retryable: bool,
    },
    /// 输入校验失败。
    #[error("validation error {code}: {message}")]
    Validation {
        /// 稳定错误码。
        code: String,
        /// 面向用户或日志的简短说明。
        message: String,
    },
    /// 存储层错误。
    #[error("storage error {code}: {message}")]
    Storage {
        /// 稳定错误码。
        code: String,
        /// 面向用户或日志的简短说明。
        message: String,
        /// 是否可自动重试。
        retryable: bool,
    },
    /// 未找到资源。
    #[error("not found {code}: {message}")]
    NotFound {
        /// 稳定错误码。
        code: String,
        /// 面向用户或日志的简短说明。
        message: String,
    },
    /// 内部错误。
    #[error("internal error {code}: {message}")]
    Internal {
        /// 稳定错误码。
        code: String,
        /// 面向用户或日志的简短说明。
        message: String,
        /// 是否可自动重试。
        retryable: bool,
    },
}

impl AppError {
    /// 构造输入校验错误。
    #[must_use]
    pub fn validation(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Validation {
            code: code.into(),
            message: message.into(),
        }
    }

    /// 本地脱敏服务不可达（连接失败、超时或非 2xx 响应）。fail-closed，可重试。
    #[must_use]
    pub fn deid_unavailable(message: impl Into<String>) -> Self {
        Self::Network {
            code: "DEID_UNAVAILABLE".to_owned(),
            message: message.into(),
            retryable: true,
        }
    }

    /// 脱敏服务 `protocol_version` 主版本与客户端不兼容。重试无意义。
    #[must_use]
    pub fn deid_protocol_mismatch(message: impl Into<String>) -> Self {
        Self::Network {
            code: "DEID_PROTOCOL_MISMATCH".to_owned(),
            message: message.into(),
            retryable: false,
        }
    }

    /// 脱敏服务报 `npu_active=false` 且配置未允许降级，fail-closed 拒绝。
    #[must_use]
    pub fn deid_degraded_rejected(message: impl Into<String>) -> Self {
        Self::Validation {
            code: "DEID_DEGRADED_REJECTED".to_owned(),
            message: message.into(),
        }
    }

    /// 脱敏服务预热/自愈等待超时仍不就绪（可达但 `npu_active=false`）。可重试。
    #[must_use]
    pub fn deid_warming_up(message: impl Into<String>) -> Self {
        Self::Network {
            code: "DEID_WARMING_UP".to_owned(),
            message: message.into(),
            retryable: true,
        }
    }

    /// 脱敏服务 `base_url` 不是回环地址，拒绝保存/连接。
    #[must_use]
    pub fn deid_base_url_not_loopback(message: impl Into<String>) -> Self {
        Self::Validation {
            code: "DEID_BASE_URL_NOT_LOOPBACK".to_owned(),
            message: message.into(),
        }
    }

    /// 是否应由 outbox / 同步层自动重试。
    ///
    /// 校验与 `NotFound` 永不重试；网络/鉴权/存储/内部错误看各自的 `retryable` 字段。
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        match self {
            Self::Network { retryable, .. }
            | Self::Auth { retryable, .. }
            | Self::Storage { retryable, .. }
            | Self::Internal { retryable, .. } => *retryable,
            Self::Validation { .. } | Self::NotFound { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AppError;

    #[test]
    fn validation_and_not_found_are_not_retryable() {
        assert!(!AppError::validation("X", "y").is_retryable());
        assert!(
            !AppError::NotFound {
                code: "N".to_owned(),
                message: "missing".to_owned(),
            }
            .is_retryable()
        );
        assert!(
            AppError::Network {
                code: "T".to_owned(),
                message: "timeout".to_owned(),
                retryable: true,
            }
            .is_retryable()
        );
        assert!(
            !AppError::Network {
                code: "T".to_owned(),
                message: "reset".to_owned(),
                retryable: false,
            }
            .is_retryable()
        );
    }
}
