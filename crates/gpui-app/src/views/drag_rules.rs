//! 拖放落点的业务判定。
use super::{
    drag_mail::{DropZone, MailDrag},
    tr,
};
use crate::i18n::I18n;
use mailbox_service::dtos::FolderDto;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(super) enum Denial {
    Missing,
    OtherAccount,
    DifferentParent,
    Descendant,
    System,
    AlreadyThere,
    ReadOnly,
    Unsupported,
    LocalTarget,
    MissingIdentity,
    HierarchyMissing,
    HierarchyMismatch,
}

impl Denial {
    pub(super) fn label(self, i18n: I18n) -> &'static str {
        match self {
            Self::Missing => tr(i18n, "投放目标已不可用", "Drop target unavailable"),
            Self::OtherAccount => tr(i18n, "无法跨账户移动", "Cannot move across accounts"),
            Self::DifferentParent => tr(
                i18n,
                "同级排序需要相同父级",
                "Reordering requires the same parent",
            ),
            Self::Descendant => tr(
                i18n,
                "无法移入自身或子文件夹",
                "Cannot move into itself or a descendant",
            ),
            Self::System => tr(
                i18n,
                "系统文件夹不可改层级",
                "System folders cannot change hierarchy",
            ),
            Self::AlreadyThere => tr(i18n, "已在目标位置", "Already in the destination"),
            Self::ReadOnly => tr(i18n, "当前没有写入权限", "Write access unavailable"),
            Self::Unsupported => tr(
                i18n,
                "此账户类型不支持移动文件夹",
                "This account type does not support moving folders",
            ),
            Self::LocalTarget => tr(
                i18n,
                "服务端文件夹不能移入本地文件夹",
                "Server folders cannot move into local folders",
            ),
            Self::MissingIdentity => tr(
                i18n,
                "文件夹缺少 Exchange 服务端标识",
                "Folder is missing an Exchange server ID",
            ),
            Self::HierarchyMissing => i18n.text("native.folder.hierarchySyncRequired"),
            Self::HierarchyMismatch => i18n.text("native.folder.hierarchyMismatch"),
        }
    }
}

pub(super) fn folder_error(i18n: I18n, error: String) -> String {
    let reason = match error.as_str() {
        "IMAP_FOLDER_HIERARCHY_SYNC_REQUIRED" => Denial::HierarchyMissing,
        "IMAP_FOLDER_HIERARCHY_MISMATCH" => Denial::HierarchyMismatch,
        "FOLDER_NAME_EMPTY" => {
            return tr(i18n, "请输入文件夹名称", "Enter a folder name").to_owned();
        }
        "FOLDER_NAME_INVALID" => {
            return tr(
                i18n,
                "文件夹名称不能包含层级分隔符或控制字符",
                "Folder names cannot contain the hierarchy separator or control characters",
            )
            .to_owned();
        }
        _ => return error,
    };
    reason.label(i18n).to_owned()
}

fn server_folder_moves(protocol: &str) -> bool {
    matches!(protocol, "ImapSmtp" | "Exchange")
}

pub(super) fn drop_verdict(
    payload: &MailDrag,
    folders: &[FolderDto],
    target: &FolderDto,
    zone: DropZone,
    protocol: &str,
    writable: bool,
) -> Result<(), Denial> {
    match payload {
        MailDrag::Account(_) => Err(Denial::Missing),
        MailDrag::Folder(id) => {
            let source = folders
                .iter()
                .find(|folder| folder.folder_id == *id)
                .ok_or(Denial::OtherAccount)?;
            folder_verdict(folders, source, target, zone, protocol, writable)
        }
        MailDrag::Messages(rows) => {
            if rows.iter().any(|mail| mail.account_id != target.account_id) {
                return Err(Denial::OtherAccount);
            }
            if rows.iter().all(|mail| mail.folder_id == target.folder_id) {
                return Err(Denial::AlreadyThere);
            }
            if !writable {
                return Err(Denial::ReadOnly);
            }
            Ok(())
        }
    }
}

fn folder_verdict(
    folders: &[FolderDto],
    source: &FolderDto,
    target: &FolderDto,
    zone: DropZone,
    protocol: &str,
    writable: bool,
) -> Result<(), Denial> {
    if source.account_id != target.account_id {
        return Err(Denial::OtherAccount);
    }
    if source.folder_id == target.folder_id {
        return Err(Denial::Descendant);
    }
    if !matches!(zone, DropZone::Inside) {
        return (source.parent_id == target.parent_id)
            .then_some(())
            .ok_or(Denial::DifferentParent);
    }
    if source.parent_id.as_ref() == Some(&target.folder_id) {
        return Err(Denial::AlreadyThere);
    }
    if source.system {
        return Err(Denial::System);
    }
    if !writable {
        return Err(Denial::ReadOnly);
    }
    if !source.local_only {
        if !server_folder_moves(protocol) {
            return Err(Denial::Unsupported);
        }
        if target.local_only {
            return Err(Denial::LocalTarget);
        }
        if protocol == "ImapSmtp" {
            match (source.imap_delimiter, target.imap_delimiter) {
                (Some(source), Some(target)) if source == target => {}
                (Some(_), Some(_)) => return Err(Denial::HierarchyMismatch),
                _ => return Err(Denial::HierarchyMissing),
            }
        }
        if protocol == "Exchange"
            && (!ews_id(&source.path)
                || !(ews_id(&target.path)
                    || ["inbox", "sentitems", "drafts", "deleteditems", "junkemail"]
                        .iter()
                        .any(|name| target.path.eq_ignore_ascii_case(name))))
        {
            return Err(Denial::MissingIdentity);
        }
    }
    let mut current = Some(target);
    for _ in 0..folders.len() {
        let Some(folder) = current else {
            return Ok(());
        };
        if folder.folder_id == source.folder_id {
            return Err(Denial::Descendant);
        }
        current = folder
            .parent_id
            .as_deref()
            .and_then(|parent| folders.iter().find(|row| row.folder_id == parent));
    }
    current.is_none().then_some(()).ok_or(Denial::Descendant)
}

fn ews_id(path: &str) -> bool {
    path.strip_prefix("ews:").is_some_and(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::reader::MailSelection;

    fn folder(id: &str, account: &str, parent: Option<&str>, kind: Option<&str>) -> FolderDto {
        FolderDto {
            folder_id: id.into(),
            account_id: account.into(),
            name: id.into(),
            path: id.into(),
            special_use: kind.map(str::to_owned),
            can_empty: matches!(kind, Some("trash" | "junk")),
            can_assign_empty: false,
            user_empty_role: false,
            system: kind.is_some(),
            subscribed: true,
            local_only: false,
            imap_delimiter: Some('/'),
            parent_id: parent.map(str::to_owned),
            sort_order: None,
        }
    }

    #[test]
    fn imap_drop_requires_matching_list_delimiters_before_highlight() {
        let source = folder("source", "a", None, None);
        let mut target = folder("target", "a", None, None);
        for (delimiter, expected) in [
            (None, Err(Denial::HierarchyMissing)),
            (Some('.'), Err(Denial::HierarchyMismatch)),
            (Some('/'), Ok(())),
        ] {
            target.imap_delimiter = delimiter;
            let folders = std::slice::from_ref(&target);
            assert_eq!(
                folder_verdict(
                    folders,
                    &source,
                    &target,
                    DropZone::Inside,
                    "ImapSmtp",
                    true
                ),
                expected
            );
            assert_eq!(
                folder_verdict(
                    folders,
                    &source,
                    &target,
                    DropZone::Before,
                    "ImapSmtp",
                    true
                ),
                Ok(())
            );
        }
    }

    #[test]
    fn folder_drop_rejects_self_descendant_system_cross_account_and_unsupported_protocol() {
        let folders = [
            folder("parent", "a", None, None),
            folder("child", "a", Some("parent"), None),
            folder("inbox", "a", None, Some("inbox")),
            folder("other", "b", None, None),
        ];
        let verdict = |source, target, zone, protocol| {
            folder_verdict(
                &folders,
                &folders[source],
                &folders[target],
                zone,
                protocol,
                true,
            )
        };
        assert_eq!(
            verdict(0, 0, DropZone::Inside, "ImapSmtp"),
            Err(Denial::Descendant)
        );
        assert_eq!(
            verdict(0, 1, DropZone::Inside, "ImapSmtp"),
            Err(Denial::Descendant)
        );
        assert_eq!(
            verdict(2, 0, DropZone::Inside, "ImapSmtp"),
            Err(Denial::System)
        );
        assert_eq!(
            verdict(0, 3, DropZone::Inside, "ImapSmtp"),
            Err(Denial::OtherAccount)
        );
        assert_eq!(
            verdict(0, 1, DropZone::Before, "ImapSmtp"),
            Err(Denial::DifferentParent)
        );
        assert_eq!(verdict(2, 0, DropZone::Before, "Graph"), Ok(()));
        assert_eq!(verdict(0, 2, DropZone::Inside, "ImapSmtp"), Ok(()));
        for protocol in ["Graph", "Jmap", "Pop3Smtp", "TempEmail"] {
            assert_eq!(
                verdict(0, 2, DropZone::Inside, protocol),
                Err(Denial::Unsupported)
            );
        }
        assert!(server_folder_moves("Exchange"));
    }

    #[test]
    fn message_drop_rejects_current_folder_and_mixed_accounts_as_a_group() {
        let target = folder("inbox", "a", None, None);
        let row = |account: &str, folder: &str| MailSelection {
            account_id: account.into(),
            folder_id: folder.into(),
            ..MailSelection::default()
        };
        let verdict = |rows| {
            drop_verdict(
                &MailDrag::Messages(rows),
                &[],
                &target,
                DropZone::Inside,
                "ImapSmtp",
                true,
            )
        };
        assert_eq!(verdict(vec![row("a", "inbox")]), Err(Denial::AlreadyThere));
        assert_eq!(
            verdict(vec![row("a", "archive"), row("b", "archive")]),
            Err(Denial::OtherAccount)
        );
        assert_eq!(verdict(vec![row("a", "archive"), row("a", "sent")]), Ok(()));
    }
}
