//! 阅读器工具条及按可用宽度收纳的操作。
use super::{
    Pane,
    icons::IconName,
    reader::Reading,
    shell::Shell,
    ui::{
        self,
        context_menu::{Menu, MenuItem, dropdown},
    },
};
use crate::actions::catalog::{ActionId, Group};
use gpui_kit::{
    Context, Div, Focusable, ParentElement, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};

#[derive(Clone, Copy)]
enum Extra {
    Preview,
    Headers,
    Export,
    Paper,
    Sender,
    Vip,
    Task,
}

impl Extra {
    fn run(self, shell: &mut Shell, w: &mut Window, cx: &mut Context<Shell>) {
        match self {
            Self::Preview => shell.preview_in_browser(w, cx),
            Self::Headers => shell.reader_source(false, w, cx),
            Self::Export => shell.reader_source(true, w, cx),
            Self::Paper => {
                if let Some(reading) = &mut shell.reading {
                    reading.controls.original_light = !reading.controls.original_light;
                    cx.notify();
                }
            }
            Self::Sender => shell.sender_action(false, w, cx),
            Self::Vip => shell.toggle_vip(w, cx),
            Self::Task => shell.sender_action(true, w, cx),
        }
    }
}

impl Shell {
    pub(crate) fn show_reader_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(reading) = &mut self.reading {
            reading.controls.find_open = true;
            self.layout.narrow = Pane::Reader;
            self.find.focus_handle(cx).focus(w, cx);
            cx.notify();
        }
    }

    pub(super) fn close_reader_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(reading) = &mut self.reading {
            reading.controls.find_open = false;
            self.find.update(cx, |input, cx| input.set_value("", w, cx));
            self.focus.focus(w, cx);
            cx.notify();
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "工具组、溢出与工具栏的布局顺序共同定义断点行为"
    )]
    pub(super) fn reader_toolbar(
        &self,
        reading: &Reading,
        width: f32,
        short: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let i18n = self.i18n;
        let mail = &reading.mail;
        let replies = [ActionId::Reply, ActionId::ReplyAll, ActionId::Forward];
        let targets = self.command_targets();
        let organize = [
            ActionId::Archive,
            ActionId::DeleteMail,
            if targets.iter().any(|row| !row.starred) {
                ActionId::AddStar
            } else {
                ActionId::RemoveStar
            },
            if targets.iter().any(|row| !row.seen) {
                ActionId::MarkRead
            } else {
                ActionId::MarkUnread
            },
            ActionId::Move,
            ActionId::Label,
            ActionId::Snooze,
        ];
        let labeled = width >= 650.;
        let reply_count = if width >= 340. { replies.len() } else { 1 };
        let organize_count = match width {
            w if w >= 470. => organize.len(),
            w if w >= 420. => 5,
            w if w >= 380. => 4,
            w if w >= 320. => 2,
            _ => 0,
        };
        let direct_preview = width >= 380. && reading.html.is_some();
        let reply_group = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(2.))
            .children(replies.iter().take(reply_count).map(|&action| {
                let spec = action.spec();
                let command = spec.command.expect("reader action has a command");
                let label = spec.label(i18n);
                let keys = spec.keys();
                let reason = self.command_unavailable(command);
                let hint = reason.map_or_else(
                    || format!("{label} ({keys})"),
                    |reason| format!("{label} · {reason}"),
                );
                let action = move |this: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
                    this.command(command, w, cx);
                };
                let button = if labeled {
                    Self::on_control(
                        ui::tooltip(
                            ui::secondary_labeled_icon(spec.id, label, spec.icon, t).h(px(28.)),
                            hint,
                        ),
                        action,
                        cx,
                    )
                } else {
                    self.icon_button(spec.id, hint, spec.icon, action, cx)
                };
                button.when(reason.is_some(), |button| {
                    button
                        .opacity(0.5)
                        .cursor_not_allowed()
                        .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                })
            }));
        let tools = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(ui::ICON_GROUP_GAP))
            .children(organize.iter().take(organize_count).map(|&action| {
                let spec = action.spec();
                let command = spec.command.expect("reader action has a command");
                let label = spec.label(i18n);
                let reason = self.command_unavailable(command);
                let hint =
                    reason.map_or_else(|| label.to_owned(), |reason| format!("{label} · {reason}"));
                let button = ui::ghost_icon_color(
                    spec.id,
                    hint,
                    spec.icon,
                    if spec.icon == IconName::StarFill {
                        t.warning
                    } else {
                        t.foreground
                    },
                    t,
                );
                Self::on_control(button, move |this, w, cx| this.command(command, w, cx), cx).when(
                    reason.is_some(),
                    |button| {
                        button
                            .opacity(0.5)
                            .cursor_not_allowed()
                            .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                    },
                )
            }));

        let generation = self.reader_generation.current();
        let mut items: Vec<_> = replies
            .iter()
            .skip(reply_count)
            .chain(organize.iter().skip(organize_count))
            .map(|id| {
                let spec = id.spec();
                let command = spec.command.expect("reader action has a command");
                MenuItem::action(*id, i18n, move |this, w, cx| {
                    if this.reader_generation.accepts(generation) {
                        this.command(command, w, cx);
                    }
                })
                .with_unavailability(self.command_unavailable(command))
            })
            .collect();
        let extras = [
            (
                Extra::Preview,
                IconName::ExternalLink,
                "native.reader.browserPreview",
                reading.html.is_some() && !direct_preview,
            ),
            (
                Extra::Headers,
                IconName::FileText,
                "native.ui.readerHeaders",
                true,
            ),
            (
                Extra::Export,
                IconName::Download,
                "native.ui.exportEml",
                true,
            ),
            (
                Extra::Paper,
                IconName::Sun,
                if reading.controls.original_light {
                    "native.reader.themeBackground"
                } else {
                    "native.reader.originalLight"
                },
                t.dark && reading.html.is_some(),
            ),
            (
                Extra::Sender,
                IconName::UserPlus,
                "native.ui.saveSender",
                self.writable(),
            ),
            (
                Extra::Vip,
                IconName::Crown,
                if mail.vip {
                    "native.ui.removeVip"
                } else {
                    "native.ui.setVip"
                },
                self.writable(),
            ),
            (
                Extra::Task,
                IconName::ListTodo,
                "native.ui.createTask",
                self.writable(),
            ),
        ];
        items.extend(
            extras
                .into_iter()
                .filter(|entry| entry.3)
                .map(|(extra, name, key, _)| {
                    let group = match extra {
                        Extra::Preview | Extra::Headers | Extra::Export | Extra::Paper => {
                            Group::Open
                        }
                        Extra::Sender | Extra::Vip | Extra::Task => Group::Manage,
                    };
                    MenuItem::new(i18n.text(key), move |this, w, cx| {
                        if !this.locked && this.reader_generation.accepts(generation) {
                            extra.run(this, w, cx);
                        }
                    })
                    .icon(name)
                    .in_group(group)
                }),
        );
        let more_label = i18n.text("native.ui.moreActions");
        let more = dropdown(
            "reader-more-anchor",
            ui::ghost_icon("reader-more", more_label, IconName::Ellipsis, t),
            Menu {
                title: more_label.into(),
                items,
            },
            cx.weak_entity(),
        );
        let find_label = format!("{} (Ctrl+F)", i18n.text("native.reader.search"));
        let find = self.icon_button(
            "reader-find",
            find_label,
            IconName::Search,
            Self::show_reader_find,
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let find = crate::harness::control_target("reader-find", find);
        #[cfg(feature = "ui-harness")]
        let more = crate::harness::control_target("reader-more", more);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(if short {
                ui::COMPACT_READER_TOOLBAR
            } else {
                40.
            }))
            .min_w_0()
            .flex_shrink_0()
            .px(px(ui::READER_INSET))
            .border_b_1()
            .border_color(rgb(t.border_soft))
            .child(reply_group)
            .child(tools)
            .child(div().flex_1().min_w_0())
            .children((!reading.controls.find_open).then_some(find))
            .children(direct_preview.then(|| {
                self.icon_button(
                    "browser-preview",
                    i18n.text("native.reader.browserPreview"),
                    IconName::ExternalLink,
                    |this, w, cx| this.preview_in_browser(w, cx),
                    cx,
                )
            }))
            .child(more)
    }
}
