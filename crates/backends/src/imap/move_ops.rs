use super::*;

/// 用 COPY 前后目标夹 `UIDNEXT`/`UIDVALIDITY` 推断单封复制得到的新 UID。
///
/// 仅当 UIDVALIDITY 不变且 `UIDNEXT` 恰好加 1 时返回拷贝前的 `UIDNEXT`（即将被分配的 UID）。
#[must_use]
pub fn infer_copied_uid(
    uid_next_before: Option<u64>,
    uid_validity_before: Option<u64>,
    uid_next_after: Option<u64>,
    uid_validity_after: Option<u64>,
) -> Option<u32> {
    let before = uid_next_before.filter(|uid| *uid > 0)?;
    let after = uid_next_after?;
    let validity_before = uid_validity_before.filter(|value| *value > 0)?;
    let validity_after = uid_validity_after?;
    if validity_before != validity_after || after != before.saturating_add(1) {
        return None;
    }
    u32::try_from(before).ok()
}

/// 仅当新旧 UID 不同且存储的 `UIDVALIDITY` 与当前 mailbox 一致时才 EXPUNGE 旧草稿。
///
/// 缺 validity 时宁可不删，避免 mailbox 重建后误删同号 UID 的其它邮件。
#[must_use]
pub fn should_replace_imap_uid(
    old_uid: u32,
    new_uid: u32,
    stored_uid_validity: Option<u64>,
    mailbox_uid_validity: Option<u64>,
) -> bool {
    if old_uid == 0 || old_uid == new_uid {
        return false;
    }
    matches!(
        (stored_uid_validity, mailbox_uid_validity),
        (Some(stored), Some(mailbox)) if stored > 0 && stored == mailbox
    )
}

/// 根据服务端能力选择安全的 UID 移动方案。
///
/// # Errors
///
/// 服务端既不支持 MOVE，也不支持 UIDPLUS 安全回退时返回校验错误。
pub fn plan_imap_move_method(has_move: bool, has_uidplus: bool) -> AppResult<ImapMoveMethod> {
    if has_move {
        Ok(ImapMoveMethod::UidMove)
    } else if has_uidplus {
        Ok(ImapMoveMethod::CopyUidExpunge)
    } else {
        Err(AppError::validation(
            "IMAP_MOVE_REQUIRES_MOVE_OR_UIDPLUS",
            "imap server must support MOVE or UIDPLUS for safe message move",
        ))
    }
}

/// 永久删除指定 UID 必须有 UIDPLUS（`UID EXPUNGE`），禁止普通 `EXPUNGE`。
///
/// # Errors
///
/// 服务端不宣告 UIDPLUS 时返回校验错误。
pub fn require_imap_uidplus(has_uidplus: bool) -> AppResult<()> {
    if has_uidplus {
        Ok(())
    } else {
        Err(AppError::validation(
            "IMAP_UIDPLUS_REQUIRED",
            "imap server must support UIDPLUS for safe UID EXPUNGE",
        ))
    }
}

pub(crate) fn imap_error_uid_already_gone(error: &async_imap::error::Error) -> bool {
    let lower = error.to_string().to_ascii_lowercase();
    lower.contains("nonexistent")
        || lower.contains("no such message")
        || lower.contains("expunged")
        || lower.contains("doesn't exist")
        || lower.contains("does not exist")
}
