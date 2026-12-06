use super::*;

pub(crate) async fn logout_quietly(mut session: ImapSession) {
    let _ = session.logout().await;
}

/// 把 mailbox 名包成 IMAP quoted-string，转义反斜杠与双引号。
pub(crate) fn quote_mailbox(mailbox: &str) -> String {
    let escaped = mailbox.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

pub(crate) async fn imap_command_with_deadline<T>(
    stage: &'static str,
    operation: impl Future<Output = Result<T, async_imap::error::Error>>,
) -> AppResult<T> {
    tokio::time::timeout(IMAP_COMMAND_DEADLINE, operation)
        .await
        .map_err(|_| {
            timeout_error(
                "IMAP_COMMAND_TIMEOUT",
                format!("{stage} exceeded 30 seconds"),
            )
        })?
        .map_err(imap_command_error)
}

pub(crate) fn is_app_imap_parse_error(error: &AppError) -> bool {
    matches!(
        error,
        AppError::Network {
            code,
            ..
        } if code == "IMAP_RESPONSE_PARSE_FAILED"
    )
}

#[allow(clippy::needless_pass_by_value)] // 作为 map_err 的函数指针，必须按值接收。
pub(crate) fn imap_command_error(error: async_imap::error::Error) -> AppError {
    let raw = error.to_string();
    // 协议解析失败：raw 常含整段 FETCH 响应，禁止原样上抛到 UI。
    if is_imap_response_parse_error(&raw) {
        return AppError::Network {
            code: "IMAP_RESPONSE_PARSE_FAILED".to_owned(),
            message: "邮件服务器返回的数据无法解析（常见于部分历史邮件格式不规范）。已跳过该批，可稍后重试同步或缩小文件夹范围。".to_owned(),
            retryable: true,
        };
    }
    AppError::Network {
        code: "IMAP_COMMAND_FAILED".to_owned(),
        message: truncate_imap_error_message(&raw),
        retryable: true,
    }
}

pub(crate) fn is_imap_response_parse_error(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("takewhile1")
        || lower.contains("during parsing of")
        || lower.contains("parse error")
        || (lower.contains("io: error") && lower.contains("fetch"))
        || (lower.contains("nom::") && lower.contains("error"))
}

/// 只有可证实的拒绝/本地输入错误才证明写入未发生；其余情况禁止自动重发。
pub(crate) fn imap_write_error(stage: &str, error: async_imap::error::Error) -> AppError {
    match error {
        error @ (async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_)) => {
            imap_command_error(error)
        }
        async_imap::error::Error::Validate(_) => AppError::validation(
            "IMAP_WRITE_INPUT_INVALID",
            "IMAP write command input is invalid",
        ),
        _ => imap_write_outcome_unknown(stage),
    }
}

/// 构造已开始或已完成远端写入后的不确定结果，要求调用方核验而非整段重放。
#[must_use]
pub fn imap_write_outcome_unknown(stage: &str) -> AppError {
    AppError::Network {
        code: "IMAP_WRITE_OUTCOME_UNKNOWN".to_owned(),
        message: format!("{stage}：远端写入可能已完成，请核验后再重试"),
        retryable: false,
    }
}

/// 截断 IMAP 错误原文，避免 Toast 被数 KB 协议 dump 淹没。
pub(crate) fn truncate_imap_error_message(raw: &str) -> String {
    const MAX: usize = 180;
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= MAX {
        return compact;
    }
    let mut out: String = compact.chars().take(MAX).collect();
    out.push('…');
    out
}

pub(crate) fn timeout_error(code: &str, message: String) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message,
        retryable: true,
    }
}

pub(crate) fn network_error(code: &str, message: String, retryable: bool) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message,
        retryable,
    }
}

pub(crate) fn auth_error(code: &str, message: String) -> AppError {
    AppError::Auth {
        code: code.to_owned(),
        message,
        retryable: false,
    }
}

pub(crate) fn is_outlook_xoauth2_retryable(error: &AppError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("authenticated but not connected")
        || text.contains("connection lost")
        || text.contains("connection reset")
        || text.contains("timed out")
        || text.contains("timeout")
        || text.contains("broken pipe")
        || text.contains("eof")
}

pub(crate) fn enrich_outlook_xoauth2_error(error: AppError) -> AppError {
    let text = error.to_string();
    if !text
        .to_ascii_lowercase()
        .contains("authenticated but not connected")
    {
        return error;
    }
    AppError::Auth {
        code: "IMAP_XOAUTH2_FAILED".to_owned(),
        message: format!(
            "{text} — Outlook/Exchange 间歇故障。已自动重试仍失败时：① 确认 outlook.com 已开启 IMAP；② 重新点「在浏览器中授权」；③ 稍后重试。"
        ),
        retryable: true,
    }
}
