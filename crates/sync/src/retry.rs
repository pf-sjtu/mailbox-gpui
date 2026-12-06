//! 同步失败重试、退避与错误上报策略。

use mailbox_core::AppError;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 同步重试策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncRetryPolicy {
    /// 首次失败后的退避时间。
    pub initial_backoff: Duration,
    /// 单次退避上限。
    pub max_backoff: Duration,
    /// 最大失败尝试次数。
    pub max_attempts: u32,
}

impl Default for SyncRetryPolicy {
    fn default() -> Self {
        Self {
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_mins(5),
            max_attempts: 5,
        }
    }
}

/// 同步失败后的决策。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncRetryDecision {
    /// 是否应继续自动重试。
    pub should_retry: bool,
    /// 下一次重试等待时间。
    #[serde(skip)]
    pub next_delay: Option<Duration>,
    /// 可写入 `sync_state` 或发给 UI 的错误报告。
    pub report: SyncFailureReport,
}

/// 同步失败结构化报告。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncFailureReport {
    /// 错误类别。
    pub category: String,
    /// 稳定错误码。
    pub code: String,
    /// 错误消息。
    pub message: String,
    /// 错误本身是否可重试。
    pub retryable: bool,
    /// 当前失败尝试次数。
    pub attempt: u32,
    /// 是否已经耗尽自动重试次数。
    pub exhausted: bool,
    /// 下一次重试等待秒数。
    pub next_delay_secs: Option<u64>,
}

impl SyncRetryPolicy {
    /// 根据错误和当前失败次数规划下一次同步重试。
    #[must_use]
    pub fn plan_failure(&self, error: &AppError, attempt: u32) -> SyncRetryDecision {
        let retryable = app_error_retryable(error);
        let exhausted = !retryable || attempt >= self.max_attempts;
        let next_delay = (!exhausted).then(|| self.backoff_for_attempt(attempt));
        SyncRetryDecision {
            should_retry: next_delay.is_some(),
            next_delay,
            report: SyncFailureReport {
                category: app_error_category(error).to_owned(),
                code: app_error_code(error).to_owned(),
                message: app_error_message(error).to_owned(),
                retryable,
                attempt,
                exhausted,
                next_delay_secs: next_delay.map(|delay| delay.as_secs()),
            },
        }
    }

    fn backoff_for_attempt(&self, attempt: u32) -> Duration {
        let shift = attempt.saturating_sub(1).min(31);
        let multiplier = 1_u64 << shift;
        self.initial_backoff
            .saturating_mul(u32::try_from(multiplier).unwrap_or(u32::MAX))
            .min(self.max_backoff)
    }
}

fn app_error_retryable(error: &AppError) -> bool {
    match error {
        AppError::Network { retryable, .. }
        | AppError::Auth { retryable, .. }
        | AppError::Storage { retryable, .. }
        | AppError::Internal { retryable, .. } => *retryable,
        AppError::Validation { .. } | AppError::NotFound { .. } => false,
    }
}

fn app_error_category(error: &AppError) -> &'static str {
    match error {
        AppError::Network { .. } => "network",
        AppError::Auth { .. } => "auth",
        AppError::Validation { .. } => "validation",
        AppError::Storage { .. } => "storage",
        AppError::NotFound { .. } => "not_found",
        AppError::Internal { .. } => "internal",
    }
}

fn app_error_code(error: &AppError) -> &str {
    match error {
        AppError::Network { code, .. }
        | AppError::Auth { code, .. }
        | AppError::Validation { code, .. }
        | AppError::Storage { code, .. }
        | AppError::NotFound { code, .. }
        | AppError::Internal { code, .. } => code,
    }
}

fn app_error_message(error: &AppError) -> &str {
    match error {
        AppError::Network { message, .. }
        | AppError::Auth { message, .. }
        | AppError::Validation { message, .. }
        | AppError::Storage { message, .. }
        | AppError::NotFound { message, .. }
        | AppError::Internal { message, .. } => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::AppError;
    use std::time::Duration;

    #[test]
    fn retryable_network_error_gets_exponential_backoff() {
        let policy = SyncRetryPolicy {
            initial_backoff: Duration::from_secs(2),
            max_backoff: Duration::from_secs(30),
            max_attempts: 5,
        };
        let error = AppError::Network {
            code: "IMAP_DISCONNECTED".to_owned(),
            message: "lost connection".to_owned(),
            retryable: true,
        };

        let decision = policy.plan_failure(&error, 3);

        assert!(decision.should_retry);
        assert_eq!(decision.next_delay, Some(Duration::from_secs(8)));
        assert_eq!(decision.report.category, "network");
        assert_eq!(decision.report.code, "IMAP_DISCONNECTED");
        assert_eq!(decision.report.attempt, 3);
        assert!(!decision.report.exhausted);
    }

    #[test]
    fn retryable_error_stops_after_max_attempts() {
        let policy = SyncRetryPolicy {
            initial_backoff: Duration::from_secs(2),
            max_backoff: Duration::from_secs(30),
            max_attempts: 3,
        };
        let error = AppError::Network {
            code: "IMAP_TIMEOUT".to_owned(),
            message: "timeout".to_owned(),
            retryable: true,
        };

        let decision = policy.plan_failure(&error, 3);

        assert!(!decision.should_retry);
        assert_eq!(decision.next_delay, None);
        assert!(decision.report.exhausted);
    }

    #[test]
    fn non_retryable_auth_error_reports_without_retry() {
        let decision = SyncRetryPolicy::default().plan_failure(
            &AppError::Auth {
                code: "AUTH_REJECTED".to_owned(),
                message: "bad password".to_owned(),
                retryable: false,
            },
            1,
        );

        assert!(!decision.should_retry);
        assert_eq!(decision.next_delay, None);
        assert_eq!(decision.report.category, "auth");
        assert!(!decision.report.retryable);
    }
}
