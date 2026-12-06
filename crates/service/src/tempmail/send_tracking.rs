use super::*;
use mailbox_storage::{DbService, TempMailSendClaim};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::future::Future;

pub(super) fn send_keys(
    base: &str,
    from: &str,
    token: Option<&str>,
    payload: &mailbox_backends::tempmail::TempMailSendRequest,
) -> Result<(String, String, String), String> {
    let hash = |value: &[u8]| {
        Sha256::digest(value)
            .iter()
            .fold(String::with_capacity(64), |mut encoded, byte| {
                let _ = write!(encoded, "{byte:02x}");
                encoded
            })
    };
    let scope = hash(
        &serde_json::to_vec(&(base.trim_end_matches('/'), from.trim().to_ascii_lowercase()))
            .map_err(|e| e.to_string())?,
    );
    let fingerprint = hash(&serde_json::to_vec(payload).map_err(|e| e.to_string())?);
    let intent = match token {
        Some(value) => Uuid::parse_str(value)
            .map_err(|_| "TEMPMAIL_INTENT_INVALID: 发送意图 ID 无效".to_owned())?
            .to_string(),
        None => format!("legacy:{fingerprint}"),
    };
    Ok((scope, intent, fingerprint))
}

/// 两个发送入口共同经过此边界；HTTP future 只在取得持久发送资格后执行。
pub(super) async fn send_with_tracking<F, Fut>(
    db: &DbService,
    scope: String,
    intent: String,
    fingerprint: String,
    confirm_previous_not_sent: bool,
    send: F,
) -> Result<TempMailSendResultDto, String>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = (Result<TempMailSendResultDto, String>, bool)>,
{
    let reserve_scope = scope.clone();
    let reserve_intent = intent.clone();
    let claim = db
        .write(move |store| {
            store.claim_temp_mail_send_with_confirmation(
                &reserve_scope,
                &reserve_intent,
                &fingerprint,
                confirm_previous_not_sent,
            )
        })
        .await
        .map_err(|error| error.to_string())?;
    if let Some(receipt) = reply_for_state(&claim)? {
        return Ok(receipt);
    }
    // 有限网络窗口明显短于持久 sending 租约，取消后仍按未知结果隔离。
    let (outcome, uncertain) =
        match tokio::time::timeout(std::time::Duration::from_mins(2), send()).await {
            Ok(outcome) => outcome,
            Err(_) => (
                Err("TEMPMAIL_SEND_TIMEOUT: 发送请求未在限时内确认".to_owned()),
                true,
            ),
        };
    let status = if outcome.is_ok() {
        "accepted"
    } else if uncertain {
        "needs_verification"
    } else {
        "rejected"
    };
    let saved = outcome.as_ref().ok().and_then(|result| result.saved);
    // 若落库失败，原先的 sending 仍阻止重试；绝不释放这个发送资格。
    db.write(move |store| store.finish_temp_mail_send(&scope, &intent, status, saved))
        .await.map_err(|error| format!("TEMPMAIL_OUTCOME_UNKNOWN: 发送结果回执写入失败，已保留隔离，请先核验再操作：{error}"))?;
    if uncertain {
        return Err(format!(
            "TEMPMAIL_OUTCOME_UNKNOWN: 服务端可能已发送，已隔离此意图并禁止直接重试。请先核对已发送记录或收件方。\n{}",
            outcome.err().unwrap_or_default()
        ));
    }
    outcome
}

/// 纯读状态查询没有网络回调，也不会占用/恢复发送资格。
pub(super) async fn check_tracked_send(
    db: &DbService,
    scope: String,
    intent: String,
    fingerprint: String,
) -> Result<TempMailSendResultDto, String> {
    let state = db
        .read(move |store| store.temp_mail_send_state(&scope, &intent, &fingerprint))
        .await
        .map_err(|error| error.to_string())?;
    reply_for_state(&state)?
        .ok_or_else(|| "TEMPMAIL_INTENT_NOT_FOUND: 未发现发送记录，本次检查未发送".to_owned())
}

fn reply_for_state(claim: &TempMailSendClaim) -> Result<Option<TempMailSendResultDto>, String> {
    match claim {
        TempMailSendClaim::Accepted(saved) => Ok(Some(TempMailSendResultDto {
            status: "ok".to_owned(), saved: *saved,
            message: Some("此发送意图已确认成功，已重放本地回执，未再次外发。".to_owned()),
        })),
        TempMailSendClaim::Blocked => Err("TEMPMAIL_SEND_IN_PROGRESS: 同内容发送仍在处理，已阻止再次外发，不能强制恢复。中断遗留记录需等待 30 分钟租约到期后核验。".to_owned()),
        TempMailSendClaim::VerificationRequired => Err("TEMPMAIL_VERIFICATION_REQUIRED: 历史同内容发送结果待核验。请先核对已发送记录或收件方，明确确认未发送后才恢复。".to_owned()),
        TempMailSendClaim::NotFound => Err("TEMPMAIL_INTENT_NOT_FOUND: 未找到发送意图，本次检查未发送。".to_owned()),
        TempMailSendClaim::Rejected => Err("TEMPMAIL_INTENT_REJECTED: 此意图已明确拒绝或已核对未发送，本次检查未发送。".to_owned()),
        TempMailSendClaim::Send => Ok(None),
    }
}

#[cfg(test)]
mod tests;
