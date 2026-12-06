//! 文件夹特殊用途识别与本地路径辅助。

use crate::{AppError, AppResult, SpecialUse};

/// 用层级分隔符把父路径与新文件夹名拼成服务端完整路径。
///
/// `parent` 为空表示在根命名空间下创建。`separator` 来自 IMAP `LIST`/`NAMESPACE`。
///
/// # Errors
///
/// 当名称为空、含分隔符或控制字符时返回校验错误。
pub fn imap_folder_path(parent: &str, name: &str, separator: char) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::validation(
            "FOLDER_NAME_EMPTY",
            "folder name must not be empty",
        ));
    }
    if name.contains(separator) || name.chars().any(char::is_control) {
        return Err(AppError::validation(
            "FOLDER_NAME_INVALID",
            "folder name must not contain the hierarchy separator or control characters",
        ));
    }
    let parent = parent.trim().trim_end_matches(separator);
    if parent.is_empty() {
        Ok(name.to_owned())
    } else {
        Ok(format!("{parent}{separator}{name}"))
    }
}

/// Gmail `X-GM-LABELS` 标签变更计划。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GmailLabelMutation {
    /// 需要追加的标签。
    pub add: Vec<String>,
    /// 需要移除的标签。
    pub remove: Vec<String>,
}

impl GmailLabelMutation {
    /// 是否无任何变更。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

/// Gmail 下「移动到文件夹 X」= 加标签 X 并移除当前非系统标签。
///
/// Gmail 把文件夹建模为标签：系统标签（`\Inbox`、`\Sent` 等，以 `\` 开头）保留，
/// 仅替换用户标签。若目标已是当前唯一用户标签则无操作。
#[must_use]
pub fn plan_gmail_label_move(current_labels: &[String], target_label: &str) -> GmailLabelMutation {
    let target = target_label.trim();
    let mut remove = Vec::new();
    for label in current_labels {
        let label = label.trim();
        if label.starts_with('\\') || label.eq_ignore_ascii_case(target) {
            continue;
        }
        remove.push(label.to_owned());
    }
    let already_present = current_labels
        .iter()
        .any(|label| label.trim().eq_ignore_ascii_case(target));
    let add = if already_present || target.is_empty() {
        Vec::new()
    } else {
        vec![target.to_owned()]
    };
    GmailLabelMutation { add, remove }
}

/// Gmail 归档 = 移除 `\Inbox` 标签，保留其余标签。
#[must_use]
pub fn plan_gmail_archive(current_labels: &[String]) -> GmailLabelMutation {
    let has_inbox = current_labels
        .iter()
        .any(|label| label.trim().eq_ignore_ascii_case("\\Inbox"));
    GmailLabelMutation {
        add: Vec::new(),
        remove: if has_inbox {
            vec!["\\Inbox".to_owned()]
        } else {
            Vec::new()
        },
    }
}

/// 从 IMAP `LIST` 属性和文件夹命名推断特殊用途。
///
/// `attributes` 应传入原始 IMAP 属性名，例如 `\Sent`、`\Drafts`。
/// 若服务端没有 SPECIAL-USE 属性，则回退到常见英文/中文命名启发式。
#[must_use]
pub fn infer_special_use<'a, I>(name: &str, path: &str, attributes: I) -> Option<SpecialUse>
where
    I: IntoIterator<Item = &'a str>,
{
    special_use_from_imap_attributes(attributes)
        .or_else(|| special_use_from_mailbox_name(path))
        .or_else(|| special_use_from_mailbox_name(name))
}

/// 从 IMAP SPECIAL-USE / LIST 属性识别特殊用途。
#[must_use]
pub fn special_use_from_imap_attributes<'a, I>(attributes: I) -> Option<SpecialUse>
where
    I: IntoIterator<Item = &'a str>,
{
    attributes
        .into_iter()
        .find_map(|attribute| match normalize_attribute(attribute).as_str() {
            "inbox" => Some(SpecialUse::Inbox),
            "sent" => Some(SpecialUse::Sent),
            "drafts" => Some(SpecialUse::Drafts),
            "trash" => Some(SpecialUse::Trash),
            "junk" => Some(SpecialUse::Junk),
            "spam" => Some(SpecialUse::System),
            "archive" | "allmail" => Some(SpecialUse::Archive),
            "all" => Some(SpecialUse::All),
            "flagged" | "starred" => Some(SpecialUse::Flagged),
            "important" => Some(SpecialUse::Important),
            _ => None,
        })
}

/// 从常见文件夹名识别特殊用途。
#[must_use]
pub fn special_use_from_mailbox_name(value: &str) -> Option<SpecialUse> {
    special_use_from_exact_mailbox_name(&terminal_folder_name(value))
}

/// 使用真实层级分隔符为无角色信息的 IMAP 列表判定系统文件夹。
/// INBOX 为 IMAP 协议保留名，与服务器是否报告 SPECIAL-USE 无关。
#[must_use]
pub fn imap_folder_role(
    path: &str,
    separator: Option<char>,
    explicit: Option<SpecialUse>,
    server_reports_roles: bool,
) -> Option<SpecialUse> {
    if path.eq_ignore_ascii_case("INBOX") {
        return Some(SpecialUse::Inbox);
    }
    if server_reports_roles || explicit.is_some() {
        return explicit;
    }
    let name = match separator.and_then(|separator| path.split_once(separator)) {
        Some((parent, child)) if parent.eq_ignore_ascii_case("INBOX") => child,
        Some(_) => return None,
        None => path,
    };
    if separator.is_some_and(|separator| name.contains(separator)) {
        return None;
    }
    special_use_from_exact_mailbox_name(&decode_imap_utf7(name))
}

/// 从 EWS `DistinguishedFolderId` 或 Graph `wellKnownName` 识别内置文件夹。
#[must_use]
pub fn well_known_folder_role(id: &str) -> Option<SpecialUse> {
    match id.to_ascii_lowercase().as_str() {
        "inbox" => Some(SpecialUse::Inbox),
        "sentitems" => Some(SpecialUse::Sent),
        "drafts" => Some(SpecialUse::Drafts),
        "deleteditems" => Some(SpecialUse::Trash),
        "junkemail" => Some(SpecialUse::Junk),
        "archive" => Some(SpecialUse::Archive),
        "msgfolderroot"
        | "root"
        | "outbox"
        | "clutter"
        | "recoverableitemsroot"
        | "recoverableitemsdeletions"
        | "recoverableitemsversions"
        | "recoverableitemspurges"
        | "scheduled"
        | "searchfolders"
        | "syncissues"
        | "conflicts"
        | "localfailures"
        | "serverfailures"
        | "conversationhistory"
        | "calendar"
        | "contacts"
        | "tasks"
        | "notes"
        | "journal"
        | "voicemail" => Some(SpecialUse::System),
        _ => None,
    }
}

/// 匹配完整名称，拒绝路径形式。
#[must_use]
pub fn special_use_from_exact_mailbox_name(value: &str) -> Option<SpecialUse> {
    if value.contains(['/', '\\']) {
        return None;
    }
    let normalized = normalize_name(value);
    match normalized.as_str() {
        "inbox" | "收件箱" | "收件匣" | "收信箱" => Some(SpecialUse::Inbox),
        "sent" | "sentmail" | "sentmessages" | "已发送" | "已发送邮件" | "寄件备份" | "寄件匣" => {
            Some(SpecialUse::Sent)
        }
        "drafts" | "draft" | "草稿" | "草稿箱" | "草稿匣" => Some(SpecialUse::Drafts),
        "trash" | "deleted" | "deleteditems" | "已删除" | "已删除邮件" | "废件箱" | "回收站" => {
            Some(SpecialUse::Trash)
        }
        // junkemail / junkmail：Outlook/M365 展示名 “Junk Email” 规范化结果
        "junk" | "spam" | "bulkmail" | "junkemail" | "junkmail" | "bulk" | "垃圾" | "垃圾邮件"
        | "垃圾箱" => Some(SpecialUse::Junk),
        "archive" | "archives" | "allmail" | "归档" | "归档邮件" | "存档" => {
            Some(SpecialUse::Archive)
        }
        _ => None,
    }
}

/// 解码 IMAP modified UTF-7（RFC 3501 5.1.3）为可读文件夹名。
///
/// 线协议形态如 `&XfJT0ZAB-` → `已发送`；`&-` 是字面量 `&`。
/// 任一编码段非法时整体原样返回，避免把服务端路径破坏成不可逆形态。
#[must_use]
pub fn decode_imap_utf7(value: &str) -> String {
    fn decode_segment(segment: &str) -> Option<String> {
        // modified BASE64:`,` 代替 `/`,无填充。
        let mut bits: u32 = 0;
        let mut bit_count = 0u8;
        let mut bytes = Vec::with_capacity(segment.len() * 3 / 4);
        for character in segment.chars() {
            let sextet = match character {
                'A'..='Z' => character as u32 - 'A' as u32,
                'a'..='z' => character as u32 - 'a' as u32 + 26,
                '0'..='9' => character as u32 - '0' as u32 + 52,
                '+' => 62,
                ',' => 63,
                _ => return None,
            };
            bits = (bits << 6) | sextet;
            bit_count += 6;
            if bit_count >= 8 {
                bit_count -= 8;
                bytes.push(u8::try_from((bits >> bit_count) & 0xFF).ok()?);
            }
        }
        // 剩余 bit 必须全为 0(BASE64 尾部填充约束)。
        if bit_count > 0 && bits & ((1 << bit_count) - 1) != 0 {
            return None;
        }
        if bytes.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        let decoded = String::from_utf16(&units).ok()?;
        if decoded.is_empty() {
            None
        } else {
            Some(decoded)
        }
    }

    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            // 无闭合 `-`:非法,整体原样返回。
            return value.to_owned();
        };
        let segment = &after[..end];
        if segment.is_empty() {
            output.push('&');
        } else if let Some(decoded) = decode_segment(segment) {
            output.push_str(&decoded);
        } else {
            return value.to_owned();
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

/// 在未发现服务端层级分隔符时，仅用于本地展示的末级名称提取。
#[must_use]
pub fn terminal_folder_name(path: &str) -> String {
    path.rsplit(['/', '\\', '.'])
        .find(|part| !part.trim().is_empty())
        .unwrap_or(path)
        .trim()
        .to_owned()
}

fn normalize_attribute(attribute: &str) -> String {
    attribute
        .trim()
        .trim_start_matches('\\')
        .trim_start_matches('$')
        .to_ascii_lowercase()
}

fn normalize_name(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .chars()
        .filter(|character| {
            !character.is_ascii_whitespace()
                && !matches!(character, '_' | '-' | '.' | '/' | '\\' | '[' | ']')
        })
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod folder_ops_tests {
    use super::*;

    #[test]
    fn builds_child_path_with_separator() {
        assert_eq!(imap_folder_path("", "Work", '/').unwrap(), "Work");
        assert_eq!(imap_folder_path("Work", "2026", '/').unwrap(), "Work/2026");
        assert_eq!(imap_folder_path("Work/", "2026", '/').unwrap(), "Work/2026");
        assert_eq!(
            imap_folder_path("Parent", "Child", '.').unwrap(),
            "Parent.Child"
        );
    }

    #[test]
    fn rejects_invalid_folder_names() {
        assert!(imap_folder_path("", "  ", '/').is_err());
        assert!(imap_folder_path("", "a/b", '/').is_err());
        assert!(imap_folder_path("", "a.b", '.').is_err());
    }

    #[test]
    fn gmail_move_replaces_user_labels_keeps_system() {
        let current = vec!["\\Inbox".to_owned(), "Old".to_owned()];
        let plan = plan_gmail_label_move(&current, "New");
        assert_eq!(plan.add, vec!["New".to_owned()]);
        assert_eq!(plan.remove, vec!["Old".to_owned()]);
    }

    #[test]
    fn gmail_move_noop_when_target_present() {
        let current = vec!["\\Inbox".to_owned(), "Work".to_owned()];
        let plan = plan_gmail_label_move(&current, "Work");
        assert!(plan.is_empty());
    }

    #[test]
    fn gmail_archive_removes_inbox_only() {
        let current = vec!["\\Inbox".to_owned(), "Work".to_owned()];
        let plan = plan_gmail_archive(&current);
        assert_eq!(plan.remove, vec!["\\Inbox".to_owned()]);
        assert!(plan.add.is_empty());
        assert!(plan_gmail_archive(&["Work".to_owned()]).is_empty());
    }
}
