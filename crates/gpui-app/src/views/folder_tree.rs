//! 账户文件夹树的顺序和分支交互。
use super::{icons::IconName, shell::Shell, ui};
use crate::state::{MailScope, QuickFilter, folder_presentation::FolderPresentation};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder as _, px,
};
use mailbox_core::SpecialUse;
use mailbox_service::dtos::FolderDto;

impl Shell {
    pub(super) fn folder_row(
        &self,
        folder: &FolderDto,
        name: &FolderPresentation,
        depth: usize,
        has_children: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = folder.folder_id.clone();
        let current = self.query.scope == MailScope::Folder(id.clone());
        let menu = id.clone();
        let tree = id.clone();
        let closed = self.collapsed_folders.contains(&tree);
        let selection = id.clone();
        let count = self.state.unread.get(&id).copied().unwrap_or_default();
        let indent = [8., 16., 24., 32., 40.][depth.min(4)];
        let kind = folder.special_use.as_deref().and_then(SpecialUse::parse);
        let group = "folder-row";
        let row = div()
            .id(format!("folder-target-{id}"))
            .group(group)
            .flex()
            .items_center()
            .pl(px(indent))
            .when(has_children, |row| {
                row.child(
                    self.icon_button(
                        format!("folder-toggle-{tree}"),
                        self.i18n.text("native.ui.toggleFolderTree"),
                        if closed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        },
                        move |this, _, cx| {
                            if !this.collapsed_folders.remove(&tree) {
                                this.collapsed_folders.insert(tree.clone());
                            }
                            cx.notify();
                        },
                        cx,
                    )
                    .aria_expanded(!closed)
                    .w(px(22.)),
                )
            })
            .child(Self::on_control(
                ui::nav_row(
                    format!("folder-{id}"),
                    name.label(),
                    folder_icon(kind),
                    (count > 0).then(|| self.i18n.unread(count)),
                    current,
                    self.theme,
                )
                .flex_1(),
                move |this, w, cx| {
                    this.scope(
                        MailScope::Folder(selection.clone()),
                        "",
                        QuickFilter::All,
                        w,
                        cx,
                    );
                },
                cx,
            ))
            .when(self.writable(), |row| {
                row.child(
                    self.icon_button(
                        format!("folder-options-{id}"),
                        self.i18n.text("native.ui.folderOptions"),
                        IconName::Ellipsis,
                        move |this, w, cx| {
                            let menu = this.folder_context_menu(&menu);
                            this.open_context_menu(menu, w.mouse_position(), w, cx);
                        },
                        cx,
                    )
                    .w(px(24.))
                    .invisible()
                    .group_hover(group, Styled::visible),
                )
            });
        #[cfg(feature = "ui-harness")]
        let row = {
            let target = format!("folder-{id}");
            row.relative().child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, (), _, _| {
                        crate::harness::record_polish_target(target, bounds);
                    },
                )
                .absolute()
                .inset_0(),
            )
        };
        let row =
            ui::context_menu::trigger(row, move |this, _, _| this.folder_context_menu(&id), cx);
        div().child(self.folder_drag(row, folder, cx))
    }
}

pub(super) fn folder_sequence<'a>(
    folders: &'a [FolderDto],
    collapsed: &std::collections::HashSet<String>,
) -> Vec<(&'a FolderDto, usize)> {
    fn visit<'a>(
        folder: &'a FolderDto,
        children: &std::collections::HashMap<Option<&str>, Vec<&'a FolderDto>>,
        depth: usize,
        collapsed: &std::collections::HashSet<String>,
        visited: &mut std::collections::HashSet<&'a str>,
        output: &mut Vec<(&'a FolderDto, usize)>,
    ) {
        if !visited.insert(&folder.folder_id) {
            return;
        }
        if depth != usize::MAX {
            output.push((folder, depth));
        }
        if depth > 64 && depth != usize::MAX {
            return;
        }
        if let Some(rows) = children.get(&Some(folder.folder_id.as_str())) {
            for child in rows {
                let next = if collapsed.contains(&folder.folder_id) {
                    usize::MAX
                } else {
                    depth.saturating_add(1)
                };
                visit(child, children, next, collapsed, visited, output);
            }
        }
    }
    let mut children: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
    for folder in folders {
        children
            .entry(folder.parent_id.as_deref())
            .or_default()
            .push(folder);
    }
    for rows in children.values_mut() {
        rows.sort_by_cached_key(|folder| {
            let kind = folder.special_use.as_deref().and_then(SpecialUse::parse);
            (
                folder.sort_order.unwrap_or(i64::MAX),
                folder_priority(kind),
                folder.name.to_lowercase(),
                &folder.folder_id,
            )
        });
    }
    let mut output = Vec::with_capacity(folders.len());
    let mut visited = std::collections::HashSet::new();
    if let Some(roots) = children.get(&None) {
        for folder in roots {
            visit(folder, &children, 0, collapsed, &mut visited, &mut output);
        }
    }
    for folder in folders {
        visit(folder, &children, 0, collapsed, &mut visited, &mut output);
    }
    output
}

fn folder_priority(kind: Option<SpecialUse>) -> u8 {
    match kind {
        Some(SpecialUse::Inbox) => 0,
        Some(SpecialUse::Drafts) => 1,
        Some(SpecialUse::Sent) => 2,
        Some(SpecialUse::Archive) => 3,
        Some(SpecialUse::Junk) => 4,
        Some(SpecialUse::Trash) => 5,
        _ => 6,
    }
}

fn folder_icon(kind: Option<SpecialUse>) -> IconName {
    match kind {
        Some(SpecialUse::Inbox) => IconName::Inbox,
        Some(SpecialUse::Drafts) => IconName::FilePenLine,
        Some(SpecialUse::Sent) => IconName::Send,
        Some(SpecialUse::Archive) => IconName::Archive,
        Some(SpecialUse::Junk) => IconName::ShieldAlert,
        Some(SpecialUse::Trash) => IconName::Trash,
        _ => IconName::Folder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_folders_precede_custom_siblings_and_collapsed_children_stay_hidden() {
        let folder = |name: &str, kind: Option<&str>, parent: Option<&str>| FolderDto {
            can_empty: false,
            can_assign_empty: false,
            user_empty_role: false,
            system: kind.is_some(),
            folder_id: name.to_owned(),
            account_id: "account".to_owned(),
            name: name.to_owned(),
            path: name.to_owned(),
            special_use: kind.map(str::to_owned),
            subscribed: true,
            local_only: false,
            imap_delimiter: None,
            parent_id: parent.map(str::to_owned),
            sort_order: None,
        };
        let rows = [
            folder("Zulu", None, None),
            folder("Junk", Some("junk"), None),
            folder("Trash", Some("trash"), None),
            folder("Inbox", Some("inbox"), None),
            folder("Projects", None, None),
            folder("Drafts", Some("drafts"), None),
            folder("Sent", Some("sent"), None),
            folder("Archive", Some("archive"), None),
            folder("Design", None, Some("Projects")),
        ];
        let collapsed = ["Projects".to_owned()].into_iter().collect();
        let order: Vec<_> = folder_sequence(&rows, &collapsed)
            .into_iter()
            .map(|(folder, _)| folder.name.as_str())
            .collect();
        assert_eq!(
            order,
            [
                "Inbox", "Drafts", "Sent", "Archive", "Junk", "Trash", "Projects", "Zulu"
            ]
        );
    }
}
