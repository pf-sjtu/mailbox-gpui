//! 按当前焦点优先显示的快捷键帮助。
use crate::{
    actions::{
        Command, KeyContext, SHORTCUTS,
        catalog::{ActionId, CLEANUP_ACTIONS, TOOL_DIRECTORY_ACTIONS},
        display_keys,
    },
    theme::SPACING,
    views::{WorkspaceRoute, shell::Shell, tr},
};
use gpui_kit::{Context, Div, Focusable, ParentElement as _, Styled, Window, div, px, rgb};

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum HelpScope {
    #[default]
    List,
    Reader,
    Compose,
    AiCleanup,
    Tools,
    Shell,
}

impl Shell {
    pub(super) fn shortcut_scope(&self, w: &Window, cx: &Context<Self>) -> HelpScope {
        if self.composer.typing(w, cx) {
            HelpScope::Compose
        } else if self.reader_body_focus.is_focused(w)
            || self.reader_header_focus.is_focused(w)
            || self.find.focus_handle(cx).is_focused(w)
        {
            HelpScope::Reader
        } else if self.route == WorkspaceRoute::Mail {
            HelpScope::List
        } else if self
            .workspaces_view
            .read(cx)
            .cleanup_shortcuts_focused(w, cx)
        {
            HelpScope::AiCleanup
        } else if self.route == WorkspaceRoute::Tools {
            HelpScope::Tools
        } else {
            HelpScope::Shell
        }
    }

    pub(super) fn shortcut_help(&self, active: HelpScope) -> Div {
        let mut scopes = [
            HelpScope::List,
            HelpScope::Reader,
            HelpScope::Compose,
            HelpScope::AiCleanup,
            HelpScope::Tools,
            HelpScope::Shell,
        ];
        if let Some(index) = scopes.iter().position(|scope| *scope == active) {
            scopes.rotate_left(index);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING[1]))
            .children(scopes.map(|scope| {
                let heading = match scope {
                    HelpScope::List => tr(self.i18n, "邮件列表", "Message list"),
                    HelpScope::Reader => tr(self.i18n, "阅读器", "Reader"),
                    HelpScope::Compose => tr(self.i18n, "撰写", "Compose"),
                    HelpScope::AiCleanup => tr(self.i18n, "AI 清理", "AI cleanup"),
                    HelpScope::Tools => WorkspaceRoute::Tools.label(self.i18n),
                    HelpScope::Shell => tr(self.i18n, "全局", "Global"),
                };
                let mut group = div().flex().flex_col().child(self.palette_section(heading));
                for entry in SHORTCUTS.iter().filter(|entry| !entry.keys.is_empty()) {
                    let key_scope = match entry.command {
                        Command::FindInMessage => HelpScope::Reader,
                        Command::ComposeNew => HelpScope::Compose,
                        _ if entry.context == KeyContext::Workspace => HelpScope::List,
                        _ => HelpScope::Shell,
                    };
                    if key_scope == scope {
                        let label = match entry.command {
                            Command::ToggleStar => self.i18n.text("native.b5a.toggleStar"),
                            Command::ToggleRead => self.i18n.text("native.b5a.toggleRead"),
                            command => ActionId::for_command(command)
                                .map_or(self.i18n.text(entry.label_key), |id| {
                                    id.spec().label(self.i18n)
                                }),
                        };
                        group = group.child(self.help_row(label, display_keys(entry)));
                    }
                }
                if scope == HelpScope::Reader {
                    for action in [ActionId::CopyText, ActionId::SelectBody] {
                        let spec = action.spec();
                        group = group.child(self.help_row(spec.label(self.i18n), spec.keys()));
                    }
                }
                let local = match scope {
                    HelpScope::AiCleanup => &CLEANUP_ACTIONS[..],
                    HelpScope::Tools => &TOOL_DIRECTORY_ACTIONS[..],
                    _ => &[],
                };
                for id in local {
                    let action = id.spec();
                    group = group.child(self.help_row(action.label(self.i18n), action.keys()));
                }
                if matches!(scope, HelpScope::List | HelpScope::Reader) {
                    group = group.child(self.help_row(
                        tr(self.i18n, "打开对象菜单", "Open context menu"),
                        "Shift+F10".into(),
                    ));
                }
                if scope == HelpScope::Compose {
                    group = group.child(self.help_row(
                        tr(self.i18n, "移动到下一项", "Move to next control"),
                        "Tab".into(),
                    ));
                }
                group
            }))
    }

    fn help_row(&self, label: &'static str, keys: String) -> Div {
        div()
            .flex()
            .justify_between()
            .gap(px(SPACING[2]))
            .px(px(SPACING[2]))
            .py(px(SPACING[1]))
            .child(label)
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(self.theme.muted))
                    .child(keys),
            )
    }
}
