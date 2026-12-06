//! GPUI 的文件夹显示语言适配。
use crate::i18n::{I18n, Locale};
use mailbox_core::Folder;
use mailbox_service::{dtos::FolderDto, folder::presentation};
use std::collections::HashMap;
use uuid::Uuid;

pub use presentation::FolderPresentation;

/// 文件夹不可用时的本地化名称。
#[must_use]
pub fn unavailable(i18n: I18n) -> &'static str {
    presentation::unavailable(i18n.locale() == Locale::ZhCn)
}

/// 计算实体的文件夹显示名。
#[must_use]
pub fn present(folders: &[Folder], i18n: I18n) -> HashMap<Uuid, FolderPresentation> {
    presentation::present(folders, i18n.locale() == Locale::ZhCn)
}

pub(crate) fn display(folders: &[FolderDto], i18n: I18n) -> HashMap<String, FolderPresentation> {
    presentation::display(folders, i18n.locale() == Locale::ZhCn)
}

pub(crate) fn hierarchy_path(folders: &[FolderDto], id: &str, i18n: I18n) -> Option<String> {
    let names = display(folders, i18n);
    let by_id: HashMap<_, _> = folders
        .iter()
        .map(|folder| (folder.folder_id.as_str(), folder))
        .collect();
    let account_id = &by_id.get(id)?.account_id;
    let mut next = id;
    let mut segments = Vec::new();
    for _ in folders {
        let folder = by_id.get(next)?;
        if &folder.account_id != account_id {
            return None;
        }
        segments.push(names.get(next)?.name.as_str());
        let Some(parent) = folder.parent_id.as_deref() else {
            segments.reverse();
            return Some(segments.join(" / "));
        };
        next = parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_confirmation_path_uses_display_names_within_the_account() {
        let folder = |id, parent_id: Option<u128>, name: &str, role: Option<&str>| FolderDto {
            folder_id: Uuid::from_u128(id).to_string(),
            account_id: Uuid::from_u128(10).to_string(),
            name: name.to_owned(),
            path: format!("ews:opaque-{id}"),
            special_use: role.map(str::to_owned),
            can_empty: false,
            can_assign_empty: false,
            user_empty_role: false,
            system: false,
            subscribed: true,
            local_only: false,
            imap_delimiter: None,
            parent_id: parent_id.map(|id| Uuid::from_u128(id).to_string()),
            sort_order: None,
        };
        let mut folders = [
            folder(1, None, "项目", None),
            folder(2, Some(1), "审阅", None),
            folder(3, Some(2), "Deleted Items", Some("trash")),
        ];
        let id = folders[2].folder_id.clone();
        let i18n = I18n::new(Locale::ZhCn);
        assert_eq!(
            hierarchy_path(&folders, &id, i18n).as_deref(),
            Some("项目 / 审阅 / 已删除")
        );
        folders[0].parent_id = Some(id.clone());
        assert_eq!(hierarchy_path(&folders, &id, i18n), None);
        folders[0].parent_id = None;
        folders[0].account_id = Uuid::from_u128(11).to_string();
        assert_eq!(hierarchy_path(&folders, &id, i18n), None);
    }
}
