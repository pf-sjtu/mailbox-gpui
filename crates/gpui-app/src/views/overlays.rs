//! 应用锁、编辑保护与邮件操作确认。
use super::{
    compose_actions::SendMode,
    icons::IconName,
    operations::Operation,
    reader::MailSelection,
    shell::{Shell, panel_head},
    tr,
    ui::{self, confirmation, form_row, scroll},
};
mod label_menu;
use crate::{
    actions::KeyContext,
    html_view::Link,
    theme::{FONT_SIZES, RADII, SPACING},
};
use gpui_kit::{
    AnyElement, Context, Div, Focusable, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, component::input::Input,
    div, prelude::FluentBuilder as _, px, rgb, rgba,
};

#[derive(Clone)]
pub(super) enum Overlay {
    None,
    Commands,
    Shortcuts,
    Link(Link),
    Text(String),
    Move(Vec<MailSelection>),
    Label(Vec<MailSelection>),
    Snooze(Vec<MailSelection>),
    Delete(Vec<MailSelection>),
    Schedule,
    CancelSend(String),
    DiscardOutbox(Vec<(String, String)>),
    AiDraft,
    SwitchDraft,
    ReplaceTemplate(String),
    FolderCreate(String, Option<String>),
    FolderRename(String),
    FolderDelete(String),
    FolderEmpty(String, mailbox_service::message::EmptyFolderPlan),
    FolderEmptyRole(String, Option<mailbox_core::SpecialUse>),
    SearchHelp,
    SearchAdvanced,
}

impl Overlay {
    fn has_prompt(&self) -> bool {
        matches!(
            self,
            Self::Label(_)
                | Self::Schedule
                | Self::AiDraft
                | Self::FolderCreate(..)
                | Self::FolderRename(_)
        )
    }

    fn has_confirmation(&self) -> bool {
        matches!(
            self,
            Self::Link(Link::External(_))
                | Self::Label(_)
                | Self::Delete(_)
                | Self::Schedule
                | Self::CancelSend(_)
                | Self::DiscardOutbox(_)
                | Self::AiDraft
                | Self::SwitchDraft
                | Self::ReplaceTemplate(_)
                | Self::FolderCreate(..)
                | Self::FolderRename(_)
                | Self::FolderDelete(_)
                | Self::FolderEmpty(..)
                | Self::FolderEmptyRole(..)
        )
    }
}

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_empty_role_confirmation(&self) -> bool {
        matches!(&self.overlay, Some(Overlay::FolderEmptyRole(..)))
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_empty_confirmation(&self) -> bool {
        matches!(&self.overlay, Some(Overlay::FolderEmpty(..)))
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_open_empty_confirmation(
        &mut self,
        folder: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_empty_folder(folder, window, cx);
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_confirm_remote_count(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Overlay::FolderEmpty(_, plan)) = &mut self.overlay else {
            return false;
        };
        if plan.local_count().is_some() {
            return false;
        }
        plan.harness_confirm_remote_count(3);
        assert_eq!(plan.confirmed_count(), Some(3));
        cx.notify();
        true
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_empty_local_count(&self) -> Option<usize> {
        match &self.overlay {
            Some(Overlay::FolderEmpty(_, plan)) => plan.local_count(),
            _ => None,
        }
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_operation_details_visible(&self) -> bool {
        matches!(&self.overlay, Some(Overlay::Text(text)) if text.starts_with("EXPUNGE rejected."))
    }

    pub(super) fn show_overlay(
        &mut self,
        overlay: Overlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked {
            return;
        }
        self.label_catalog.clear();
        self.empty_folder_check = None;
        if let Overlay::Delete(rows) = &overlay
            && crate::actions::catalog::ActionId::DeleteMail
                .spec()
                .reversible
            && !self.delete_is_irreversible(rows)
        {
            self.operate(Operation::Delete, rows.clone(), window, cx);
            return;
        }
        if matches!(overlay, Overlay::None) {
            let old = self.overlay.take();
            self.advanced_search = None;
            self.composer.next = None;
            match old {
                Some(Overlay::SearchHelp) => self.search_help_button.focus(window, cx),
                Some(Overlay::SearchAdvanced) => self.search.focus_handle(cx).focus(window, cx),
                _ => self.overlay_focus.restore(&self.focus, window, cx),
            }
        } else {
            if self.overlay.is_none() {
                self.overlay_focus.remember(window, cx);
            }
            let has_confirmation = overlay.has_confirmation();
            let has_input = matches!(overlay, Overlay::Commands);
            if matches!(overlay, Overlay::Commands | Overlay::Shortcuts) {
                self.begin_palette(window, cx);
            }
            let initial = if let Overlay::FolderRename(id) = &overlay {
                self.state
                    .folders
                    .values()
                    .flatten()
                    .find(|folder| &folder.folder_id == id)
                    .map(|f| f.name.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let placeholder = if has_input {
                tr(
                    self.i18n,
                    "搜索动作、文件夹或设置",
                    "Find commands, folders, or settings",
                )
            } else {
                ""
            };
            self.prompt.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
                input.set_value(initial, window, cx);
            });
            self.overlay = Some(overlay);
            self.load_label_catalog(window, cx);
            self.detail_scroll = gpui_kit::ScrollHandle::new();
            if matches!(
                self.overlay,
                Some(Overlay::SearchHelp | Overlay::Shortcuts | Overlay::Text(_))
            ) {
                self.search_help_panel.focus(window, cx);
            } else if has_confirmation {
                self.overlay_focus.cancel.focus(window, cx);
            } else if has_input {
                self.prompt.focus_handle(cx).focus(window, cx);
            } else {
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn lock_screen(&self, cx: &Context<Self>) -> AnyElement {
        let heading = if self.initialized {
            tr(self.i18n, "Mailbox 已锁定", "Mailbox is locked")
        } else {
            tr(self.i18n, "正在检查应用锁", "Checking application lock")
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(self.theme.background))
            .child(
                div()
                    .w(px(360.))
                    .bg(rgb(self.theme.surface))
                    .p(px(SPACING[7]))
                    .rounded(px(RADII[2]))
                    .border_1()
                    .border_color(rgb(self.theme.border))
                    .flex()
                    .flex_col()
                    .gap(px(SPACING[4]))
                    .child(
                        div()
                            .text_size(px(FONT_SIZES[6]))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading),
                    )
                    .when(self.initialized, |card| {
                        let label = tr(self.i18n, "应用口令", "Application passphrase");
                        card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SPACING[1]))
                                .child(label)
                                .child(
                                    Input::new(&self.passphrase)
                                        .aria_label(label)
                                        .disabled(self.working),
                                )
                                .when_some(self.lock_error.as_ref(), |field, error| {
                                    field.child(
                                        div()
                                            .text_color(rgb(self.theme.danger))
                                            .child(error.clone()),
                                    )
                                }),
                        )
                        .child(self.button(
                            "unlock",
                            tr(self.i18n, "解锁", "Unlock"),
                            true,
                            Self::unlock,
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn overlay_view(&self, overlay: &Overlay, cx: &mut Context<Self>) -> AnyElement {
        let (zh, en) = match overlay {
            Overlay::None => ("", ""),
            Overlay::Commands => ("命令面板", "Command palette"),
            Overlay::Shortcuts => ("键盘快捷键", "Keyboard shortcuts"),
            Overlay::Link(_) => ("确认打开链接", "Confirm external link"),
            Overlay::Text(_) => ("详情", "Details"),
            Overlay::Move(_) => ("移动到文件夹", "Move to folder"),
            Overlay::Label(_) => ("添加标签", "Add label"),
            Overlay::Snooze(_) => ("稍后处理", "Snooze"),
            Overlay::Delete(_) => ("删除邮件", "Delete mail"),
            Overlay::Schedule => ("定时发送", "Schedule send"),
            Overlay::CancelSend(_) => ("取消定时发送", "Cancel scheduled send"),
            Overlay::DiscardOutbox(_) => ("放弃同步操作", "Discard sync operations"),
            Overlay::AiDraft => ("AI 辅助写信", "AI draft assistance"),
            Overlay::SwitchDraft => ("保留编辑内容", "Keep draft changes"),
            Overlay::ReplaceTemplate(_) => ("应用模板", "Apply template"),
            Overlay::FolderCreate(..) => ("新建文件夹", "New folder"),
            Overlay::FolderRename(_) => ("重命名文件夹", "Rename folder"),
            Overlay::FolderDelete(_) => ("删除文件夹", "Delete folder"),
            Overlay::FolderEmpty(..) => ("清空文件夹", "Empty folder"),
            Overlay::FolderEmptyRole(..) => ("清空角色", "Empty folder role"),
            Overlay::SearchHelp => ("搜索语法", "Search syntax"),
            Overlay::SearchAdvanced => ("高级搜索", "Advanced search"),
        };
        let head = panel_head(self.theme)
            .bg(gpui_kit::transparent_black())
            .justify_between()
            .child(tr(self.i18n, zh, en))
            .when(!overlay.has_confirmation(), |head| {
                head.child(self.icon_button(
                    "close-overlay",
                    self.i18n.text("native.shell.dismiss"),
                    IconName::X,
                    |this, w, cx| this.show_overlay(Overlay::None, w, cx),
                    cx,
                ))
            });
        let (content, confirm) = if overlay.has_confirmation() {
            let (body, confirm) = self.confirm_panel(overlay, cx);
            (body, Some(confirm))
        } else {
            (
                match overlay {
                    Overlay::Commands => self.command_panel(false, cx),
                    Overlay::Shortcuts => self.command_panel(true, cx),
                    Overlay::Text(text) => div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .child(text.clone()),
                    Overlay::Move(rows) => self.move_chooser(rows, cx),
                    Overlay::Snooze(rows) => self.snooze_chooser(rows, cx),
                    Overlay::SearchHelp => self.search_help(cx),
                    Overlay::SearchAdvanced => self.advanced_search_panel(cx),
                    _ => div(),
                },
                None,
            )
        };
        let hint = self.i18n.text("native.folder.detailsScroll");
        let scrollable = confirm.is_some()
            || matches!(
                overlay,
                Overlay::Text(_) | Overlay::Shortcuts | Overlay::SearchAdvanced
            );
        let scroll_body = if matches!(overlay, Overlay::Commands) {
            content.into_any_element()
        } else if scrollable {
            let focus = if confirm.is_some() || matches!(overlay, Overlay::SearchAdvanced) {
                &self.overlay_scroll_focus
            } else {
                &self.search_help_panel
            };
            scroll::region(
                "overlay-body",
                hint,
                focus,
                &self.detail_scroll,
                div().p(px(SPACING[4])).child(content),
                self.theme,
            )
            .into_any_element()
        } else {
            div()
                .id("overlay-body")
                .track_scroll(&self.detail_scroll)
                .overflow_y_scroll()
                .min_h_0()
                .p(px(SPACING[4]))
                .child(content)
                .into_any_element()
        };
        let footer = confirm.map(|confirm| {
            let cancel = self
                .button(
                    "cancel-overlay",
                    self.i18n.text("native.b1.cancel"),
                    false,
                    |this, w, cx| this.show_overlay(Overlay::None, w, cx),
                    cx,
                )
                .track_focus(&self.overlay_focus.cancel);
            #[cfg(feature = "ui-harness")]
            let cancel = crate::harness::control_target("cancel-overlay", cancel);
            confirmation::footer(self.theme)
                .child(cancel)
                .child(confirm)
        });
        div()
            .id("workspace-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(self.theme.foreground << 8 | 0x28))
            .p(px(SPACING[6]))
            .flex()
            .items_center()
            .when(matches!(overlay, Overlay::Commands), |shell| {
                shell.items_start()
            })
            .justify_center()
            .key_context(KeyContext::Overlay.name())
            .on_action(
                cx.listener(|this, _: &crate::actions::DismissOverlay, w, cx| {
                    this.show_overlay(Overlay::None, w, cx);
                }),
            )
            .child(
                div()
                    .id("overlay-card")
                    .role(gpui_kit::Role::Dialog)
                    .aria_label(tr(self.i18n, zh, en))
                    .when(overlay.has_confirmation(), |card| {
                        let focus = &self.overlay_focus;
                        let mut order = vec![
                            focus.cancel.clone(),
                            focus.submit.clone(),
                            self.overlay_scroll_focus.clone(),
                        ];
                        if overlay.has_prompt() {
                            order.push(self.prompt.focus_handle(cx));
                        }
                        if matches!(overlay, Overlay::Label(_)) {
                            order.extend(self.label_catalog.iter().map(|(_, focus)| focus.clone()));
                        }
                        confirmation::tab_scope(card, order)
                    })
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        if matches!(
                            this.overlay,
                            Some(Overlay::SearchHelp | Overlay::SearchAdvanced)
                        ) {
                            this.show_overlay(Overlay::None, window, cx);
                        }
                    }))
                    .w(px(560.))
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .bg(rgb(self.theme.surface_raised))
                    .border_1()
                    .border_color(rgb(self.theme.border))
                    .rounded(px(RADII[2]))
                    .child(head)
                    .overflow_hidden()
                    .when(matches!(overlay, Overlay::Commands), |card| {
                        card.key_context(crate::actions::PALETTE_CONTEXT)
                            .on_action(cx.listener(
                                |this, _: &crate::actions::NextPaletteResult, _, cx| {
                                    this.step_palette(false, cx);
                                },
                            ))
                            .on_action(cx.listener(
                                |this, _: &crate::actions::PrevPaletteResult, _, cx| {
                                    this.step_palette(true, cx);
                                },
                            ))
                            .child(self.palette_search())
                    })
                    .when(
                        matches!(overlay, Overlay::Text(text) if text.len() > 420)
                            || matches!(overlay, Overlay::SearchHelp | Overlay::Shortcuts),
                        |card| {
                            card.child(scroll::hint(
                                if matches!(overlay, Overlay::SearchHelp) {
                                    self.i18n.text("native.search.helpScroll")
                                } else {
                                    hint
                                },
                                self.theme,
                            ))
                        },
                    )
                    .child(scroll_body)
                    .children(footer),
            )
            .into_any_element()
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_help_scroll_focus(&self, window: &Window) -> bool {
        self.search_help_panel.is_focused(window)
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_detail_has_overflow(&self) -> bool {
        self.detail_scroll.max_offset().y > px(1.)
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_detail_at_bottom(&self) -> bool {
        let max = self.detail_scroll.max_offset().y;
        max > px(0.) && self.detail_scroll.offset().y <= -max + px(1.)
    }

    fn move_chooser(&self, messages: &[MailSelection], cx: &Context<Self>) -> Div {
        let mut choices = div().flex().flex_col().items_start();
        let Some(account) = messages.first().map(|row| &row.account_id) else {
            return choices;
        };
        if messages.iter().any(|row| &row.account_id != account) {
            return choices.child(tr(
                self.i18n,
                "请选择同一账户的邮件",
                "Select messages from one account",
            ));
        }
        if let Some(folders) = self.state.folders.get(account) {
            let names = crate::state::folder_presentation::display(folders, self.i18n);
            for folder in folders {
                let Some(name) = names.get(&folder.folder_id) else {
                    continue;
                };
                let id = folder.folder_id.clone();
                let rows = messages.to_vec();
                choices = choices.child(self.button(
                    format!("move-to-{id}"),
                    name.label(),
                    false,
                    move |this, w, cx| {
                        this.close_palette(w, cx);
                        this.operate(Operation::Move(id.clone()), rows.clone(), w, cx);
                    },
                    cx,
                ));
            }
        }
        choices
    }

    fn snooze_chooser(&self, messages: &[MailSelection], cx: &Context<Self>) -> Div {
        let mut choices = div().flex().flex_wrap();
        for (seconds, zh, en) in [
            (Some(3_600), "一小时后", "In one hour"),
            (Some(86_400), "一天后", "In one day"),
            (Some(604_800), "一周后", "In one week"),
            (None, "取消稍后处理", "Remove snooze"),
        ] {
            let rows = messages.to_vec();
            choices = choices.child(self.button(
                (
                    "snooze",
                    u64::try_from(seconds.unwrap_or_default()).unwrap_or_default(),
                ),
                tr(self.i18n, zh, en),
                false,
                move |this, w, cx| {
                    this.close_palette(w, cx);
                    this.operate(
                        Operation::Snooze(
                            seconds.map(|seconds| chrono::Utc::now().timestamp() + seconds),
                        ),
                        rows.clone(),
                        w,
                        cx,
                    );
                },
                cx,
            ));
        }
        choices
    }

    #[allow(clippy::too_many_lines, reason = "确认对话框的内容与提交动作集中声明")]
    fn confirm_panel(&self, overlay: &Overlay, cx: &Context<Self>) -> (Div, gpui_kit::AnyElement) {
        if let Overlay::SwitchDraft = overlay {
            let details = div()
                .child(tr(
                    self.i18n,
                    "先保存草稿再离开当前编辑。",
                    "Save the draft before leaving this editor.",
                ))
                .children(self.composer.notice.clone());
            let confirm = self.button(
                "save-before-switch",
                tr(self.i18n, "保存并继续", "Save and continue"),
                true,
                Self::switch_draft_save,
                cx,
            );
            return (
                details,
                confirm
                    .track_focus(&self.overlay_focus.submit)
                    .into_any_element(),
            );
        }
        if let Overlay::Link(Link::External(url)) = overlay {
            let url = url.clone();
            let details = div()
                .flex()
                .flex_col()
                .gap(px(SPACING[2]))
                .min_w_0()
                .child(url.host_str().unwrap_or_default().to_owned())
                .child(self.i18n.text("native.b1.externalLinkScope"))
                .child(div().whitespace_normal().child(url.as_str().to_owned()));
            let confirm = self.button(
                "open-external",
                tr(self.i18n, "打开链接", "Open link"),
                true,
                move |this, w, cx| {
                    if this.locked {
                        return;
                    }
                    if let Err(error) = mailbox_service::network_policy::require_network_access() {
                        this.report(error.to_string(), cx);
                        return;
                    }
                    cx.open_url(url.as_str());
                    this.show_overlay(Overlay::None, w, cx);
                },
                cx,
            );
            return (
                details,
                confirm
                    .track_focus(&self.overlay_focus.submit)
                    .into_any_element(),
            );
        }
        let has_input = overlay.has_prompt();
        let overlay = overlay.clone();
        let mut body = div().flex().flex_col().gap(px(SPACING[2]));
        if let Overlay::Delete(rows) = &overlay {
            body = body.child(self.delete_label(rows)).child(format!(
                "{} {}",
                self.i18n.text("native.b1.countMessages"),
                rows.len()
            ));
        }
        if let Overlay::FolderDelete(id) = &overlay {
            body = body
                .child(self.folder_label(id))
                .child(self.i18n.text("native.b1.deleteFolderScope"));
        }
        if let Overlay::CancelSend(id) = &overlay
            && let Some(row) = self.outbox.iter().find(|row| &row.id == id)
        {
            body = body
                .child(row.account_label.clone())
                .children(row.subject.clone())
                .child(self.i18n.text("native.b1.cancelScheduledScope"));
        }
        if let Overlay::AiDraft = &overlay {
            body = body.child(self.i18n.text("native.b1.draftAiScope"));
        }
        if let Overlay::DiscardOutbox(entries) = &overlay {
            body = body.child(
                self.i18n
                    .text("outbox.discardHint")
                    .replace("{count}", &entries.len().to_string()),
            );
        }
        if let Overlay::FolderEmptyRole(id, role) = &overlay {
            if let Some((account, folder)) = self.state.accounts.iter().find_map(|account| {
                self.state
                    .folders
                    .get(&account.account_id)?
                    .iter()
                    .find(|folder| folder.folder_id == *id)
                    .map(|folder| (account, folder))
            }) {
                body = body
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(account.display_name.clone()),
                    )
                    .child(self.folder_label(id));
                if !folder.path.starts_with("ews:") && folder.path != folder.name {
                    body = body.child(
                        div()
                            .whitespace_normal()
                            .child(mailbox_core::decode_imap_utf7(&folder.path)),
                    );
                }
            } else {
                body = body.child(self.folder_label(id));
            }
            body = body.child(self.i18n.text(if role.is_some() {
                "native.folder.assignEmptyDetail"
            } else {
                "native.folder.revokeEmptyDetail"
            }));
        }
        if let Overlay::FolderEmpty(folder_id, plan) = &overlay {
            let details = plan.local_count().map_or_else(
                || {
                    self.i18n
                        .text("native.folder.emptyConfirmServer")
                        .to_owned()
                },
                |count| {
                    self.i18n
                        .text("native.folder.emptyConfirmLocal")
                        .replace("{count}", &count.to_string())
                },
            );
            let (path, account_id) = plan.target();
            let account_id = account_id.to_string();
            let path = if path.starts_with("ews:") {
                self.state
                    .folders
                    .get(&account_id)
                    .and_then(|folders| {
                        crate::state::folder_presentation::hierarchy_path(
                            folders, folder_id, self.i18n,
                        )
                    })
                    .unwrap_or_else(|| self.folder_label(folder_id))
            } else {
                mailbox_core::decode_imap_utf7(path)
            };
            let account = self
                .state
                .accounts
                .iter()
                .find(|account| account.account_id == account_id);
            let name = account.map_or_else(
                || account_id.clone(),
                |account| {
                    if account.display_name.is_empty() {
                        account.email.clone()
                    } else {
                        account.display_name.clone()
                    }
                },
            );
            let count = plan.confirmed_count().map_or_else(
                || self.i18n.text("native.b4.emptyRemoteCount").to_owned(),
                |count| count.to_string(),
            );
            body = body
                .children(
                    [
                        ("native.b4.emptyAccount", name),
                        ("native.b4.emptyPath", path),
                        ("native.b4.emptyCount", count),
                    ]
                    .map(|(label, value)| {
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(SPACING[2]))
                            .child(
                                div()
                                    .text_color(rgb(self.theme.muted))
                                    .child(self.i18n.text(label).to_owned()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(value),
                            )
                    }),
                )
                .child(details);
            if plan.confirmed_count().is_none() {
                body = body.child(ui::feedback::inline(
                    ui::feedback::Tone::Warn,
                    self.i18n.text("native.b5a.emptyCountUnavailable"),
                    self.theme,
                ));
                let target = folder_id.clone();
                let verify = if self.empty_folder_check.is_some() {
                    ui::secondary(
                        "verify-empty-count",
                        self.i18n.text("native.b5a.emptyCountChecking"),
                        self.theme,
                    )
                    .tab_stop(false)
                    .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                } else {
                    self.button(
                        "verify-empty-count",
                        self.i18n.text("native.b5a.emptyCountVerify"),
                        false,
                        move |this, w, cx| this.confirm_empty_folder(target.clone(), w, cx),
                        cx,
                    )
                };
                body = body.child(verify.track_focus(&self.overlay_focus.submit));
            }
        }
        if has_input {
            let hint = match overlay {
                Overlay::Schedule => tr(
                    self.i18n,
                    "本地时间 YYYY-MM-DD HH:MM",
                    "Local time YYYY-MM-DD HH:MM",
                ),
                Overlay::Label(_) => tr(self.i18n, "标签名称", "Label name"),
                Overlay::AiDraft => tr(self.i18n, "请说明希望如何撰写", "Describe what to draft"),
                _ => tr(self.i18n, "文件夹名称", "Folder name"),
            };
            body = body.child(form_row::above(
                hint,
                Input::new(&self.prompt).aria_label(hint),
                None,
            ));
        }
        if let Overlay::Label(rows) = &overlay {
            body = body.child(self.label_actions(rows, cx));
        }
        let label = match &overlay {
            Overlay::DiscardOutbox(..) => crate::actions::catalog::ActionId::DiscardOutbox
                .spec()
                .label(self.i18n),
            Overlay::FolderEmpty(..) => self.i18n.text("native.folder.emptyExecute"),
            Overlay::FolderEmptyRole(_, role) => self.i18n.text(match role {
                Some(mailbox_core::SpecialUse::Trash) => "native.folder.confirmAssignTrash",
                Some(_) => "native.folder.confirmAssignJunk",
                None => "native.folder.confirmRevokeRole",
            }),
            _ => self.i18n.text("native.b1.confirm"),
        };
        let label = if let Overlay::FolderEmpty(_, plan) = &overlay
            && let Some(count) = plan.confirmed_count()
        {
            self.i18n
                .text("native.b4.emptyExecute")
                .replace("{count}", &count.to_string())
        } else {
            label.to_owned()
        };
        let destructive = matches!(
            overlay,
            Overlay::FolderDelete(..) | Overlay::FolderEmpty(..) | Overlay::DiscardOutbox(..)
        ) || matches!(&overlay, Overlay::Delete(rows) if self.delete_is_irreversible(rows));
        let confirm_control: Stateful<Div> =
            confirmation::submit("confirm-overlay", label, destructive, self.theme);
        if matches!(&overlay, Overlay::FolderEmpty(_, plan) if plan.confirmed_count().is_none()) {
            return (
                body,
                ui::secondary(
                    "confirm-overlay",
                    self.i18n.text("native.folder.emptyExecute"),
                    self.theme,
                )
                .tab_stop(false)
                .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                .opacity(0.6)
                .into_any_element(),
            );
        }
        let confirm = Self::on_control(
            confirm_control,
            move |this, w, cx| {
                let input = this.prompt.read(cx).value().trim().to_owned();
                if has_input && input.is_empty() {
                    return;
                }
                if let Overlay::Schedule = overlay {
                    use chrono::TimeZone as _;
                    let epoch = chrono::NaiveDateTime::parse_from_str(&input, "%Y-%m-%d %H:%M")
                        .ok()
                        .and_then(|local| chrono::Local.from_local_datetime(&local).single())
                        .map(|time| time.timestamp());
                    if let Some(epoch) = epoch.filter(|time| *time > chrono::Utc::now().timestamp())
                    {
                        this.close_palette(w, cx);
                        this.send_draft(SendMode::At(epoch), w, cx);
                    } else {
                        this.report(
                            tr(
                                this.i18n,
                                "请输入明确的未来本地时间",
                                "Enter an unambiguous future local time",
                            )
                            .to_owned(),
                            cx,
                        );
                    }
                    return;
                }
                this.close_palette(w, cx);
                match &overlay {
                    Overlay::Delete(rows) => this.operate(Operation::Delete, rows.clone(), w, cx),
                    Overlay::Label(rows) => {
                        this.operate(Operation::AddLabel(input), rows.clone(), w, cx);
                    }
                    Overlay::AiDraft => this.request_ai_draft(input, w, cx),
                    Overlay::ReplaceTemplate(id) => this.apply_template(id.clone(), w, cx),
                    Overlay::FolderCreate(id, parent) => {
                        this.create_folder(id.clone(), parent.as_deref(), input, w, cx);
                    }
                    Overlay::FolderRename(id) => {
                        this.folder_action("rename", id.clone(), input, w, cx);
                    }
                    Overlay::FolderDelete(id) => {
                        this.folder_action("delete", id.clone(), input, w, cx);
                    }
                    Overlay::FolderEmptyRole(folder, role) => {
                        this.set_empty_role(folder.clone(), *role, w, cx);
                    }
                    Overlay::FolderEmpty(folder, plan) => {
                        this.empty_folder(folder.clone(), plan.clone(), w, cx);
                    }
                    Overlay::CancelSend(id) => this.cancel_scheduled(id.clone(), w, cx),
                    Overlay::DiscardOutbox(entries) => this.run_outbox_action(
                        entries.clone(),
                        mailbox_service::message::OutboxControl::Discard,
                        w,
                        cx,
                    ),
                    _ => {}
                }
            },
            cx,
        );
        let confirm = confirm.track_focus(&self.overlay_focus.submit);
        #[cfg(feature = "ui-harness")]
        let confirm = crate::harness::control_target("confirm-overlay", confirm);
        (body, confirm.into_any_element())
    }

    fn delete_is_irreversible(&self, rows: &[MailSelection]) -> bool {
        rows.iter().any(|row| {
            !self
                .state
                .folders
                .get(&row.account_id)
                .into_iter()
                .flatten()
                .any(|folder| {
                    folder.special_use.as_deref() == Some("trash")
                        && folder.folder_id != row.folder_id
                })
        })
    }

    fn delete_label(&self, rows: &[MailSelection]) -> &'static str {
        if self.delete_is_irreversible(rows) {
            tr(
                self.i18n,
                "其中的邮件可能被永久删除。",
                "Some messages may be permanently deleted.",
            )
        } else {
            tr(
                self.i18n,
                "将邮件移入已删除文件夹。",
                "Move these messages to Trash.",
            )
        }
    }
}
