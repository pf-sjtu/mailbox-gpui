//! 命令面板结果与键盘选择。
use crate::{
    actions::Command,
    state::{MailScope, QuickFilter},
    theme::{FONT_SIZES, SPACING},
    views::{WorkspaceRoute, overlays::Overlay, shell::Shell, tr},
};
use gpui_kit::{
    Context, Div, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement, Styled,
    Window,
    component::input::{Input, InputEvent},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};

mod help;
mod results;
use help::HelpScope;

#[derive(Default)]
pub(in crate::views) struct PaletteState {
    scope: HelpScope,
    current: usize,
    show_disabled: bool,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Group {
    Object,
    View,
    Danger,
    Tool,
    Setting,
}

enum Target {
    Command(Command),
    Route(WorkspaceRoute),
    Setting(&'static str),
    Folder(String),
    EmptyFolder(String),
    Search(String),
}

struct ResultRow {
    group: Group,
    label: String,
    keys: String,
    scope: Option<String>,
    disabled: Option<&'static str>,
    target: Target,
}

impl ResultRow {
    fn available(group: Group, label: impl Into<String>, target: Target) -> Self {
        Self {
            group,
            label: label.into(),
            target,
            keys: String::new(),
            scope: None,
            disabled: None,
        }
    }
}

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_single_key_idle(&self) -> bool {
        self.reading.is_none() && self.overlay.is_none()
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_palette_selected(&self) -> usize {
        self.palette_state.current
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_palette_query(
        &mut self,
        query: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt
            .update(cx, |prompt, cx| prompt.set_value(query, w, cx));
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_show_disabled(&mut self, cx: &mut Context<Self>) {
        self.palette_state.show_disabled = true;
        cx.notify();
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_help_is_list(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Shortcuts))
            && self.palette_state.scope == HelpScope::List
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_focus_ai_cleanup(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.workspaces_view
            .update(cx, |view, cx| view.harness_b4_focus_cleanup(w, cx));
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_help_is_ai_cleanup(&self) -> bool {
        matches!(self.overlay, Some(Overlay::Shortcuts))
            && self.palette_state.scope == HelpScope::AiCleanup
    }

    pub(in crate::views) fn begin_palette(&mut self, w: &Window, cx: &Context<Self>) {
        self.palette_state = PaletteState {
            scope: self.shortcut_scope(w, cx),
            ..Default::default()
        };
    }

    pub(in crate::views) fn open_account_setting(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_scoped_setting(
            "settings.accounts.connection",
            Some(id.to_owned()),
            None,
            w,
            cx,
        );
    }

    pub(in crate::views) fn palette_input(
        &mut self,
        event: &InputEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.overlay, Some(Overlay::Commands)) {
            return;
        }
        match event {
            InputEvent::Change => {
                self.palette_state.current = 0;
                self.detail_scroll
                    .set_offset(gpui_kit::point(px(0.), px(0.)));
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                self.run_palette_row(self.palette_state.current, w, cx);
            }
            _ => {}
        }
    }

    pub(in crate::views) fn step_palette(&mut self, back: bool, cx: &mut Context<Self>) {
        let rows = self.command_results(cx);
        let enabled = rows.iter().filter(|row| row.disabled.is_none()).count();
        if enabled == 0 {
            return;
        }
        self.palette_state.current = step(self.palette_state.current, enabled, back);
        self.detail_scroll
            .scroll_to_item(result_position(&rows, self.palette_state.current));
        cx.notify();
    }

    fn run_palette_row(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self
            .command_results(cx)
            .into_iter()
            .filter(|row| row.disabled.is_none())
            .nth(index)
        else {
            return;
        };
        let scope = self.palette_state.scope;
        self.close_palette(w, cx);
        match row.target {
            Target::Command(Command::ShowShortcuts) => {
                self.show_overlay(Overlay::Shortcuts, w, cx);
                self.palette_state.scope = scope;
                cx.notify();
            }
            Target::Command(command) => self.command(command, w, cx),
            Target::Route(route) => self.navigate(route, w, cx),
            Target::Setting(id) => self.open_setting(id, w, cx),
            Target::EmptyFolder(id) => self.confirm_empty_folder(id, w, cx),
            Target::Folder(id) => self.scope(MailScope::Folder(id), "", QuickFilter::All, w, cx),
            Target::Search(query) => self.scope(MailScope::Inbox, &query, QuickFilter::All, w, cx),
        }
    }

    pub(in crate::views) fn palette_search(&self) -> Div {
        let prompt = tr(
            self.i18n,
            "搜索动作、文件夹或设置",
            "Find commands, folders, or settings",
        );
        div()
            .flex_shrink_0()
            .px(px(SPACING[4]))
            .pt(px(SPACING[2]))
            .child(Input::new(&self.prompt).aria_label(prompt))
    }

    pub(in crate::views) fn command_panel(&self, shortcuts: bool, cx: &Context<Self>) -> Div {
        if shortcuts {
            return self.shortcut_help(self.palette_state.scope);
        }
        let rows = self.command_results(cx);
        let mut list = div()
            .id("palette-result-scroll")
            .flex()
            .flex_col()
            .min_h_0()
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .px(px(SPACING[4]))
            .pb(px(SPACING[4]))
            .gap(px(1.));
        let mut group = None;
        for (index, row) in rows.iter().filter(|row| row.disabled.is_none()).enumerate() {
            if group != Some(row.group) {
                group = Some(row.group);
                let label = match row.group {
                    Group::Object => tr(self.i18n, "当前对象", "Current selection"),
                    Group::View => tr(self.i18n, "视图", "Views"),
                    Group::Tool => tr(self.i18n, "工具", "Tools"),
                    Group::Setting => tr(self.i18n, "设置项", "Settings"),
                    Group::Danger => self.i18n.text("native.b5a.dangerActions"),
                };
                list = list.child(self.palette_section(label));
            }
            let selected = index == self.palette_state.current;
            let button = self
                .button(
                    ("palette-result", index),
                    row.label.clone(),
                    false,
                    move |this, w, cx| this.run_palette_row(index, w, cx),
                    cx,
                )
                .flex_1()
                .justify_start()
                .min_w_0()
                .border_0()
                .bg(rgb(if selected {
                    self.theme.selected
                } else {
                    self.theme.surface_raised
                }))
                .aria_selected(selected);
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .when(selected, |row| row.bg(rgb(self.theme.selected)))
                    .child(button)
                    .children(row.scope.as_ref().map(|scope| {
                        div()
                            .max_w(px(160.))
                            .truncate()
                            .text_size(px(FONT_SIZES[1]))
                            .text_color(rgb(self.theme.muted))
                            .child(scope.clone())
                    }))
                    .when(!row.keys.is_empty(), |result| {
                        result.child(
                            div()
                                .flex_shrink_0()
                                .pr(px(SPACING[2]))
                                .text_size(px(FONT_SIZES[1]))
                                .text_color(rgb(self.theme.muted))
                                .child(row.keys.clone()),
                        )
                    }),
            );
        }
        list = self.palette_disabled_results(list, &rows, cx);
        div().flex().flex_col().min_h_0().child(list)
    }

    fn palette_disabled_results(
        &self,
        mut list: gpui_kit::Stateful<Div>,
        rows: &[ResultRow],
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let disabled = rows.iter().filter(|row| row.disabled.is_some()).count();
        if disabled > 0 {
            list = list.child(
                self.button(
                    "palette-disabled",
                    format!(
                        "{} ({disabled})",
                        tr(self.i18n, "当前不可用", "Unavailable")
                    ),
                    false,
                    |this, _, cx| {
                        this.palette_state.show_disabled = !this.palette_state.show_disabled;
                        cx.notify();
                    },
                    cx,
                )
                .aria_expanded(self.palette_state.show_disabled),
            );
            if self.palette_state.show_disabled {
                list = list.children(rows.iter().filter_map(|row| {
                    row.disabled.map(|reason| {
                        div()
                            .px(px(SPACING[2]))
                            .py(px(SPACING[1]))
                            .text_color(rgb(self.theme.muted))
                            .child(row.label.clone())
                            .children(row.scope.as_ref().map(|scope| {
                                div()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_size(px(FONT_SIZES[1]))
                                    .child(scope.clone())
                            }))
                            .child(div().text_size(px(FONT_SIZES[1])).child(reason))
                    })
                }));
            }
        }
        list
    }

    fn palette_section(&self, label: &'static str) -> Div {
        div()
            .mt(px(SPACING[2]))
            .px(px(SPACING[2]))
            .text_size(px(FONT_SIZES[1]))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(rgb(self.theme.muted))
            .child(label)
    }
}

fn step(current: usize, count: usize, back: bool) -> usize {
    let current = current.min(count - 1);
    if back {
        (current + count - 1) % count
    } else {
        (current + 1) % count
    }
}

fn result_position(rows: &[ResultRow], active: usize) -> usize {
    let mut group = None;
    let mut index = 0;
    for (i, row) in rows.iter().filter(|row| row.disabled.is_none()).enumerate() {
        if group != Some(row.group) {
            group = Some(row.group);
            index += 1;
        }
        if active == i {
            break;
        }
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn result_navigation_wraps_both_directions() {
        assert_eq!(step(0, 3, true), 2);
        assert_eq!(step(2, 3, false), 0);
        assert_eq!(step(0, 1, true), 0);
    }
}
