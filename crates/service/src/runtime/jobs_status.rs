use super::*;

/// 判断错误是否属于单夹作用域错误（如 403 / ErrorFolderNotFound），而非账户级凭证失效。
pub(crate) fn is_folder_scoped_ews_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    let has_account_auth = [
        "401",
        "unauthorized",
        "error_access_denied",
        "erroraccessdenied",
        "invalid_grant",
        "oauth_access_missing",
        "credential_missing",
        "credentials_missing",
        "password_missing",
    ]
    .iter()
    .any(|code| lower.contains(code));
    if has_account_auth {
        return false;
    }
    lower.contains("errorfoldernotfound")
        || lower.contains("error_folder_not_found")
        || lower.contains("403")
        || lower.contains("forbidden")
}

/// 判断错误属于账户级同步失败还是单夹级错误（"folder" vs "account"）。
pub(crate) fn sync_error_scope(error: &str) -> &'static str {
    if is_folder_scoped_ews_error(error) {
        "folder"
    } else {
        "account"
    }
}

pub(crate) fn authentication_rejected(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    if [
        "timeout",
        "timed out",
        "connection",
        "disconnected",
        "unexpected eof",
        "unavailable",
        "proxy",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return false;
    }
    if lower.contains("authenticated but not connected") || is_folder_scoped_ews_error(error) {
        return false;
    }
    [
        "401",
        "unauthorized",
        "error_access_denied",
        "erroraccessdenied",
        "credential_missing",
        "credentials_missing",
        "authenticationfailed",
        "authentication failed",
        "invalid_grant",
        "ews_auth_failed",
        "login failed",
        "password_missing",
    ]
    .iter()
    .any(|code| lower.contains(code))
}

pub(crate) fn report_status(report: &AccountSyncReportDto) -> &'static str {
    let failed = report.folders.iter().filter(|f| f.error.is_some()).count();
    if failed == 0 {
        "completed"
    } else if failed == report.folders.len() {
        "failed"
    } else {
        "partial"
    }
}

pub(crate) fn inbox_result_status(
    result: &Result<AccountSyncReportDto, String>,
    inbox_ids: &[String],
    scope: &str,
) -> Option<String> {
    match result {
        Ok(report) => {
            let reports: Vec<_> = report
                .folders
                .iter()
                .filter(|f| {
                    inbox_ids.contains(&f.folder_id)
                        || (f.folder_id.is_empty() && f.name == "INBOX")
                })
                .collect();
            if reports.is_empty() {
                return None;
            }
            let failed = reports.iter().filter(|f| f.error.is_some()).count();
            Some(
                if failed == 0 {
                    "completed"
                } else if failed == reports.len() {
                    "failed"
                } else {
                    "partial"
                }
                .into(),
            )
        }
        Err(error)
            if matches!(scope, "inbox" | "account")
                && !error.contains("CANCELLED")
                && !error.contains("DISABLED")
                && !error.contains("APP_LOCKED") =>
        {
            Some("failed".into())
        }
        Err(_) => None,
    }
}

pub(crate) fn retry_delay(scope: &str, attempt: u32) -> Duration {
    if scope == "folder" {
        Duration::from_mins(10)
    } else {
        Duration::from_secs(
            15_u64
                .saturating_mul(1_u64 << attempt.saturating_sub(1).min(5))
                .min(300),
        )
    }
}

/// 认证失败按 K-9 实践长退避 60min；瞬时错误走指数退避。
pub(crate) fn failure_backoff(auth_failed: bool, scope: &str, attempt: u32) -> Duration {
    if auth_failed {
        Duration::from_hours(1)
    } else {
        retry_delay(scope, attempt)
    }
}

/// 成功后的下次 due 秒数：Inbox/账户 = 用户轮询间隔；其他文件夹 = max(10min, 轮询间隔)，
/// 保证非 Inbox 文件夹永远不会比 Inbox 收得更勤。
pub(crate) fn success_due_secs(scope: &str, poll_secs: u64) -> u64 {
    if scope == "folder" {
        poll_secs.max(600)
    } else {
        poll_secs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ews_auth_401_vs_folder_403_and_not_found_classification() {
        for account_auth in [
            "HTTP 401 Unauthorized",
            "ERROR_ACCESS_DENIED",
            "ErrorAccessDenied: invalid token",
            "EWS_AUTH_FAILED",
        ] {
            assert!(authentication_rejected(account_auth), "{account_auth}");
            assert_eq!(sync_error_scope(account_auth), "account");
        }
        for folder_err in [
            "EWS_AUTH_FAILED: EWS authentication failed (HTTP 403 Forbidden)",
            "HTTP 403 Forbidden",
            "ErrorFolderNotFound: specified folder not found",
            "error_folder_not_found",
        ] {
            assert!(!authentication_rejected(folder_err), "{folder_err}");
            assert_eq!(sync_error_scope(folder_err), "folder");
        }
    }
}
