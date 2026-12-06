//! 文件夹显示遵循本地化特殊用途与已知父级名称。

use crate::dtos::FolderDto;
use mailbox_core::{Folder, SpecialUse};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// 可用于导航、移动选择器与命令面板的显示名。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderPresentation {
    /// 人类可读的名称。
    pub name: String,
    /// 同名时补充已知父级名称。
    pub parent: Option<String>,
}

impl FolderPresentation {
    /// 合并名称和消歧提示。
    #[must_use]
    pub fn label(&self) -> String {
        self.parent.as_ref().map_or_else(
            || self.name.clone(),
            |parent| format!("{} · {parent}", self.name),
        )
    }
}

fn pair(chinese: bool, zh: &'static str, en: &'static str) -> &'static str {
    if chinese { zh } else { en }
}

/// 目标已删除或不在可用账号表中时的本地化标签。
#[must_use]
pub fn unavailable(chinese: bool) -> &'static str {
    pair(chinese, "文件夹不可用", "Folder unavailable")
}

fn name(kind: Option<SpecialUse>, fallback: &str, chinese: bool) -> String {
    match kind {
        Some(SpecialUse::Inbox) => pair(chinese, "收件箱", "Inbox"),
        Some(SpecialUse::Sent) => pair(chinese, "已发送", "Sent"),
        Some(SpecialUse::Drafts) => pair(chinese, "草稿箱", "Drafts"),
        Some(SpecialUse::Trash) => pair(chinese, "已删除", "Trash"),
        Some(SpecialUse::Junk) => pair(chinese, "垃圾邮件", "Junk"),
        Some(SpecialUse::Archive) => pair(chinese, "归档", "Archive"),
        _ if fallback.trim().is_empty() => return unavailable(chinese).to_owned(),
        _ => return fallback.to_owned(),
    }
    .to_owned()
}

/// 利用真实父级关系消歧，同账户任意深度均适用。
#[must_use]
pub fn present(folders: &[Folder], chinese: bool) -> HashMap<Uuid, FolderPresentation> {
    let by_id: HashMap<_, _> = folders.iter().map(|folder| (folder.id, folder)).collect();
    let mut counts = HashMap::new();
    for folder in folders {
        if folder.special_use.is_none() {
            *counts
                .entry((folder.account_id, folder.name.to_lowercase()))
                .or_insert(0) += 1;
        }
    }
    folders
        .iter()
        .map(|folder| {
            let mut parents = Vec::new();
            if folder.special_use.is_none()
                && counts[&(folder.account_id, folder.name.to_lowercase())] > 1
            {
                let mut seen = HashSet::from([folder.id]);
                let mut next = folder.parent_id;
                while let Some(parent) = next
                    .filter(|parent| seen.insert(*parent))
                    .and_then(|id| by_id.get(&id))
                    .filter(|p| p.account_id == folder.account_id)
                {
                    parents.push(name(parent.special_use, &parent.name, chinese));
                    next = parent.parent_id;
                }
            }
            parents.reverse();
            (
                folder.id,
                FolderPresentation {
                    name: name(folder.special_use, &folder.name, chinese),
                    parent: (!parents.is_empty()).then(|| parents.join(" / ")),
                },
            )
        })
        .collect()
}

/// 为文件夹 DTO 计算共享的本地化名称。
#[must_use]
pub fn display(folders: &[FolderDto], chinese: bool) -> HashMap<String, FolderPresentation> {
    let entities: Vec<_> = folders
        .iter()
        .filter_map(|folder| {
            Some(Folder {
                id: folder.folder_id.parse().ok()?,
                account_id: folder.account_id.parse().ok()?,
                name: folder.name.clone(),
                path: String::new(),
                special_use: folder.special_use.as_deref().and_then(SpecialUse::parse),
                subscribed: folder.subscribed,
                parent_id: folder
                    .parent_id
                    .as_ref()
                    .and_then(|parent| parent.parse().ok()),
            })
        })
        .collect();
    present(&entities, chinese)
        .into_iter()
        .map(|(id, display)| (id.to_string(), display))
        .collect()
}
