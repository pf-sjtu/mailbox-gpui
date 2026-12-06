//! 从动作目录、工作区和设置注册表生成命令结果。
use super::{Group, ResultRow, Target};
use crate::{
    actions::{
        Command, SHORTCUTS,
        catalog::{ActionId, Target as ActionTarget},
        display_keys,
    },
    views::{WorkspaceRoute, shell::Shell, tr},
};
use gpui_kit::Context;

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_batch_palette_move_disabled(&self, cx: &Context<Self>) -> bool {
        matches!(
            self.overlay,
            Some(crate::views::overlays::Overlay::Commands)
        ) && self.command_results(cx).iter().any(|result| {
            matches!(result.target, Target::Command(Command::MoveMessage))
                && result.disabled.is_some()
                && result.scope.is_some()
        })
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_batch_matches_mail_actions(&mut self, cx: &Context<Self>) -> bool {
        let targets = self.command_targets();
        let Some(first) = targets.first() else {
            return false;
        };
        let row = self.row_context_menu(first);
        let batch = self.harness_all_batch_items();
        let palette = self.command_results(cx);
        let Some(more) = self.harness_current_menu() else {
            return false;
        };
        let same = |left: &crate::views::ui::context_menu::MenuItem,
                    right: &crate::views::ui::context_menu::MenuItem| {
            left.label == right.label
                && left.unavailable == right.unavailable
                && left.scope == right.scope
        };
        let agree =
            targets.len() == 2
                && row.title == batch.title
                && row.title == more.title
                && more
                    .items
                    .iter()
                    .all(|item| batch.items.iter().any(|batch| same(item, batch)))
                && [
                    Command::Archive,
                    Command::DeleteMessage,
                    Command::ToggleRead,
                    Command::MoveMessage,
                ]
                .into_iter()
                .all(|command| {
                    let id = Self::mail_command_action(command, &targets).expect("邮件组织动作");
                    let label = id.spec().label(self.i18n);
                    let Some(item) = batch.items.iter().find(|item| item.label == label) else {
                        return false;
                    };
                    let scope = format!(
                        "{} · {}",
                        batch.title,
                        self.mail_scope_label(item.scope.expect("邮件动作范围"))
                    );
                    row.items.iter().any(|row| same(row, item)) && palette.iter().any(|result| {
                        matches!(result.target, Target::Command(candidate) if candidate == command)
                            && result.label == label
                            && result.disabled == item.unavailable
                            && result.scope.as_deref() == Some(scope.as_str())
                    }) && (id != ActionId::Move || item.unavailable.is_some())
                });
        println!("UI_B4_CHECK batch_row_palette_labels_reasons_scopes_match={agree}");
        agree
    }

    pub(super) fn command_results(&self, cx: &Context<Self>) -> Vec<ResultRow> {
        let query = self.prompt.read(cx).value().trim().to_owned();
        let folded = query.to_lowercase();
        let matches = |label: &str| label.to_lowercase().contains(&folded);
        let mut rows = Vec::new();
        let targets = self.command_targets();
        for entry in SHORTCUTS {
            let command = entry.command;
            if matches!(command, Command::CommandPalette | Command::DismissOverlay) {
                continue;
            }
            let mail_action = Self::mail_command_action(command, &targets);
            let id = mail_action.or_else(|| ActionId::for_command(command));
            let action = id.map(ActionId::spec);
            let name = self.i18n.text(entry.label_key);
            let label = action.as_ref().map_or(name, |spec| spec.label(self.i18n));
            if matches(label) || matches(name) {
                rows.push(ResultRow {
                    group: if action.as_ref().is_some_and(|spec| {
                        matches!(spec.target, ActionTarget::Mail | ActionTarget::Body)
                    }) {
                        Group::Object
                    } else {
                        Group::View
                    },
                    label: label.into(),
                    keys: display_keys(entry),
                    scope: mail_action
                        .filter(|id| id.spec().target == ActionTarget::Mail)
                        .and_then(|id| {
                            targets
                                .first()
                                .filter(|_| self.route == WorkspaceRoute::Mail)
                                .map(|first| {
                                    format!(
                                        "{} · {}",
                                        self.mail_menu_title(first, &targets),
                                        self.mail_scope_label(self.mail_action_scope(id, &targets)),
                                    )
                                })
                        }),
                    disabled: self.command_unavailable(command),
                    target: Target::Command(command),
                });
            }
        }
        rows.extend(self.empty_folder_result(matches));
        for route in WorkspaceRoute::ALL
            .into_iter()
            .filter(|route| !route.is_settings())
        {
            let label = route.label(self.i18n);
            if matches(label) {
                let group = if route == WorkspaceRoute::Mail {
                    Group::View
                } else {
                    Group::Tool
                };
                rows.push(ResultRow::available(group, label, Target::Route(route)));
            }
        }
        self.append_folder_results(&mut rows, matches);
        for entry in crate::views::settings::search_settings(&query) {
            let label = format!(
                "{} · {} · {}",
                entry.name(self.i18n),
                entry.category.label(self.i18n),
                entry.purpose(self.i18n)
            );
            rows.push(ResultRow::available(
                Group::Setting,
                label,
                Target::Setting(entry.id),
            ));
        }
        if !query.is_empty() && rows.iter().all(|row| row.disabled.is_some()) {
            let label = format!("{} · {query}", tr(self.i18n, "搜索邮件", "Search mail"));
            rows.push(ResultRow::available(
                Group::View,
                label,
                Target::Search(query),
            ));
        }
        rows.sort_by_key(|row| row.group);
        rows
    }

    fn empty_folder_result(&self, matches: impl Fn(&str) -> bool) -> Option<ResultRow> {
        let crate::state::MailScope::Folder(id) = &self.query.scope else {
            return None;
        };
        if self.route != WorkspaceRoute::Mail {
            return None;
        }
        let (local, disabled) = self.empty_folder_scope(id)?;
        let label = ActionId::EmptyFolder.spec().label(self.i18n);
        let name = self.folder_label(id);
        if !matches(label) && !matches(&name) {
            return None;
        }
        let scope = if local {
            tr(self.i18n, "本机", "Local")
        } else {
            tr(self.i18n, "远端", "Server")
        };
        Some(ResultRow {
            group: Group::Danger,
            label: label.into(),
            keys: String::new(),
            scope: Some(format!("{name} · {scope}")),
            disabled,
            target: Target::EmptyFolder(id.clone()),
        })
    }

    fn append_folder_results(&self, rows: &mut Vec<ResultRow>, matches: impl Fn(&str) -> bool) {
        for account in &self.state.accounts {
            let Some(folders) = self.state.folders.get(&account.account_id) else {
                continue;
            };
            let account_name = if account.display_name.is_empty() {
                &account.email
            } else {
                &account.display_name
            };
            let names = crate::state::folder_presentation::display(folders, self.i18n);
            for folder in folders {
                let Some(name) = names.get(&folder.folder_id) else {
                    continue;
                };
                let label = format!("{account_name} · {}", name.label());
                if matches(&label) {
                    rows.push(ResultRow::available(
                        Group::View,
                        label,
                        Target::Folder(folder.folder_id.clone()),
                    ));
                }
            }
        }
    }
}
