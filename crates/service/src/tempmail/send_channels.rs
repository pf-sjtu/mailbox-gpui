use super::*;

/// 只有结构化业务拒绝、鉴权和明确的请求校验失败能证明未发出。
fn send_error_is_uncertain(error: &mailbox_core::AppError) -> bool {
    match error {
        mailbox_core::AppError::Auth { code, .. } if code == "TEMPMAIL_AUTH_FAILED" => false,
        mailbox_core::AppError::Validation { code, .. }
            if matches!(
                code.as_str(),
                "TEMPMAIL_SEND_REJECTED"
                    | "TEMPMAIL_JWT_EMPTY"
                    | "TEMPMAIL_ADMIN_PASSWORD_EMPTY"
                    | "TEMPMAIL_FROM_INVALID"
            ) =>
        {
            false
        }
        mailbox_core::AppError::Network {
            code,
            message,
            retryable: false,
        } if code == "TEMPMAIL_HTTP_STATUS_FAILED" => {
            let prefix = message.split(':').next().unwrap_or(message);
            !(400..=499)
                .filter(|status| *status != 408)
                .any(|status| prefix.contains(&format!("HTTP {status}")))
        }
        _ => true,
    }
}

pub(super) async fn send_channels(
    client: &mailbox_backends::tempmail::TempMailClient,
    jwt: &str,
    admin: Option<&str>,
    from_mail: &str,
    payload: &mailbox_backends::tempmail::TempMailSendRequest,
    grant_note: String,
) -> (Result<TempMailSendResultDto, String>, bool) {
    let mut uncertain = false;
    let outcome = async {
    match client.send_mail(jwt, payload).await {
        Ok(result) if result.is_success() => {
            let grant_message = if grant_note.is_empty() {
                None
            } else {
                Some(grant_note)
            };
            Ok(TempMailSendResultDto {
                status: result.status,
                saved: result.saved,
                message: result.message.or(grant_message),
            })
        }
        Ok(result) => Err(format!(
            "发送失败（发件人 {from_mail} → {}）：{}",
            payload.to_mail,
            result.message.unwrap_or(result.status)
        )),
        Err(user_error) => {
            uncertain = send_error_is_uncertain(&user_error);
            let user_text = user_error.to_string();
            // 仅对余额/业务拒绝回退管理员代发；HTTP 超时后回退可能造成双发。
            if let Some(admin_password) = admin
                && !uncertain
                && temp_mail_error_allows_admin_fallback(&user_text)
            {
                match client
                    .admin_send_mail(admin_password, from_mail, payload)
                    .await
                {
                    Ok(result) if result.is_success() => {
                        return Ok(TempMailSendResultDto {
                            status: result.status,
                            saved: result.saved,
                            message: Some(format!(
                                "用户通道失败后已用管理员代发成功。用户错误：{} {}",
                                strip_app_error_prefix(&user_text),
                                grant_note
                            )),
                        });
                    }
                    Ok(result) => return Err(admin_send_failure(
                        from_mail, &payload.to_mail, &user_text,
                        &result.message.unwrap_or(result.status), &grant_note,
                    )),
                    Err(admin_error) => {
                        uncertain = send_error_is_uncertain(&admin_error);
                        return Err(admin_send_failure(
                            from_mail, &payload.to_mail, &user_text,
                            &strip_app_error_prefix(&admin_error.to_string()), &grant_note,
                        ));
                    }
                }
            }

            let lower = user_text.to_ascii_lowercase();
            if lower.contains("no balance") || lower.contains("余额") {
                return Err(format!(
                    "发送失败：地址 {from_mail} 发信余额不足（No balance）。\n\
                     {grant}\n\
                     处理：设置 → 临时邮箱 → 填写 Admin 密码并开启「自动授予发信权限」，保存后再发。",
                    grant = if grant_note.is_empty() {
                        "当前未配置 Admin，无法自动补额度。"
                    } else {
                        grant_note.as_str()
                    },
                ));
            }
            Err(format!(
                "发送失败（{from_mail} → {}）：{}\n{}",
                payload.to_mail,
                strip_app_error_prefix(&user_text),
                grant_note
            ))
        }
    }
    }.await;
    (outcome, uncertain)
}

fn admin_send_failure(
    from_mail: &str,
    to: &str,
    user_error: &str,
    admin_error: &str,
    grant_note: &str,
) -> String {
    format!(
        "发送失败（发件人 {from_mail} → {to}）。\n\
         · 用户通道：{user}\n\
         · 管理员代发：{admin_error}\n\
         · {grant}\n\
         请检查：Admin 密码、上游发信通道（Resend/SMTP/SEND_MAIL）、收件人是否合法。",
        user = strip_app_error_prefix(user_error),
        grant = if grant_note.is_empty() {
            "未尝试自动授予额度"
        } else {
            grant_note
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_and_invalid_confirmation_are_unknown_even_if_body_mentions_rejection() {
        use mailbox_core::AppError;
        for error in [
            AppError::validation("TEMPMAIL_SEND_OUTCOME_UNKNOWN", "missing acknowledgement"),
            AppError::Network {
                code: "TEMPMAIL_HTTP_STATUS_FAILED".into(),
                message: "temp mail endpoint returned HTTP 500: No balance HTTP 400".into(),
                retryable: true,
            },
            AppError::Network {
                code: "TEMPMAIL_HTTP_STATUS_FAILED".into(),
                message: "temp mail endpoint returned HTTP 408: HTTP 400".into(),
                retryable: false,
            },
        ] {
            assert!(send_error_is_uncertain(&error));
        }
        assert!(!send_error_is_uncertain(&AppError::validation(
            "TEMPMAIL_SEND_REJECTED",
            "denied"
        )));
    }
}
