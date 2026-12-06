//! 扩展工作区中独立于界面的流程判断。

pub(super) fn verification_code(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    let prefix_end = [
        "verification code",
        "security code",
        "one-time code",
        "otp",
        "验证码",
        "校验码",
    ]
    .into_iter()
    .filter_map(|keyword| lower.find(keyword).map(|i| i + keyword.len()))
    .min()?;
    let tail = &text[prefix_end..];
    let end = tail.floor_char_boundary(tail.len().min(80));
    tail[..end]
        .split(|ch: char| !ch.is_ascii_digit())
        .find(|digits| (4..=8).contains(&digits.len()))
}

pub(super) const fn personal_mode(mode: TempMode) -> bool {
    matches!(mode, TempMode::Personal)
}

pub(super) fn preview_message(selected: Option<&str>) -> Option<&str> {
    selected.filter(|id| !id.trim().is_empty())
}

pub(super) fn restore_position<T>(rows: &mut Vec<T>, position: usize, row: T) {
    rows.insert(position.min(rows.len()), row);
}

pub(super) fn matches_task(filter: TaskFilter, status: &str) -> bool {
    match filter {
        TaskFilter::All => true,
        TaskFilter::Open => status == "open",
        TaskFilter::Completed => status == "completed",
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum TempMode {
    #[default]
    Personal,
    Global,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum TaskFilter {
    All,
    #[default]
    Open,
    Completed,
}

#[cfg(test)]
mod tests {
    use super::{
        TaskFilter, TempMode, matches_task, personal_mode, preview_message, restore_position,
        verification_code,
    };

    #[test]
    fn otp_uses_verification_context() {
        assert_eq!(verification_code("验证码： 847295"), Some("847295"));
        assert_eq!(
            verification_code("Your verification code is 7961"),
            Some("7961")
        );
        assert_eq!(verification_code("Invoice 847295"), None);
        assert_eq!(verification_code("OTP 123456789"), None);
    }

    #[test]
    fn global_temp_inbox_excludes_personal_operations() {
        assert!(personal_mode(TempMode::Personal));
        assert!(!personal_mode(TempMode::Global));
    }

    #[test]
    fn rule_preview_requires_current_mail() {
        assert_eq!(preview_message(None), None);
        assert_eq!(preview_message(Some("  ")), None);
        assert_eq!(preview_message(Some("mail-id")), Some("mail-id"));
    }

    #[test]
    fn cleanup_undo_restores_original_position() {
        let mut candidates = vec!["first", "third"];
        restore_position(&mut candidates, 1, "second");
        assert_eq!(candidates, ["first", "second", "third"]);
    }

    #[test]
    fn task_filter_keeps_requested_status() {
        assert!(matches_task(TaskFilter::All, "completed"));
        assert!(matches_task(TaskFilter::Open, "open"));
        assert!(!matches_task(TaskFilter::Open, "completed"));
        assert!(matches_task(TaskFilter::Completed, "completed"));
        assert!(!matches_task(TaskFilter::Completed, "open"));
    }
}
