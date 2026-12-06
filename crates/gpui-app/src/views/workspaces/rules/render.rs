//! 本地规则列表和匹配预览。

mod menu;
mod page;
mod preview;
mod summary;

use crate::{
    state::folder_presentation,
    views::ui::{
        self,
        context_menu::{Menu, MenuItem, dropdown},
    },
};
use gpui_kit::{
    Context, Div, ParentElement, StatefulInteractiveElement as _, Styled,
    component::{Disableable, switch::Switch},
    div, px, rgb,
};
use mailbox_service::dtos::MailRuleDto;
use summary::{action_text, condition_text};

use super::{WorkspacesView, preview_message, rule_request};
use crate::views::workspaces::widgets::row;

impl WorkspacesView {
    fn rule_account_picker(&self, cx: &Context<Self>) -> Div {
        let i18n = self.snapshot.i18n;
        let accounts = self
            .snapshot
            .accounts
            .iter()
            .map(|account| {
                let label = if account.display_name.is_empty() {
                    &account.email
                } else {
                    &account.display_name
                };
                (
                    account.account_id.clone(),
                    label.clone(),
                    account.email.clone(),
                )
            })
            .collect::<Vec<_>>();
        let selected = self
            .account(self.rule.account.as_deref())
            .map(|a| a.account_id.as_str());
        let label = accounts
            .iter()
            .find(|(id, _, _)| Some(id.as_str()) == selected)
            .map(|(_, label, _)| label.clone())
            .unwrap_or_default();
        let selected = selected.map(str::to_owned);
        let view = cx.weak_entity();
        let account_label = i18n.text("native.rules.account");
        let items: Vec<_> = accounts
            .into_iter()
            .map(|(id, name, email)| {
                let current = selected.as_ref() == Some(&id);
                let label = if name == email {
                    name
                } else {
                    format!("{name} · {email}")
                };
                let view = view.clone();
                MenuItem::new(account_label, move |_, w, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.idle() {
                            this.select_rule_account(id.clone());
                            this.refresh(false, w, cx);
                        }
                    });
                })
                .captioned(label)
                .checked(current)
            })
            .collect();
        let disabled = !self.idle() || items.is_empty();
        row().child(self.hint(account_label)).child(
            dropdown(
                "rule-account-anchor",
                ui::secondary("rule-account-picker", label.clone(), self.snapshot.theme)
                    .aria_label(format!("{account_label} · {label}")),
                Menu {
                    title: account_label.into(),
                    items,
                },
                self.shell.clone(),
            )
            .disabled(disabled),
        )
    }

    #[allow(clippy::too_many_lines, reason = "卡片信息和操作按阅读顺序声明")]
    fn render_rule(
        &self,
        index: usize,
        rule: &MailRuleDto,
        writable: bool,
        cx: &Context<Self>,
    ) -> Div {
        let i18n = self.snapshot.i18n;
        let t = self.snapshot.theme;
        let shell = self.shell.upgrade();
        let folders = shell
            .as_ref()
            .and_then(|shell| shell.read(cx).state.folders.get(&rule.account_id))
            .map_or(&[][..], Vec::as_slice);
        let names = folder_presentation::display(folders, i18n);
        let id = rule.id.clone();
        let name = rule.name.clone();
        let enabled = rule.enabled;
        let toggle_view = cx.weak_entity();
        let toggle_label = format!("{} · {name}", i18n.text("native.rules.enabled"));
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(crate::theme::SPACING[1]))
            .child(
                row()
                    .child(self.heading(rule.name.clone()))
                    .child(self.hint(format!("#{}", index + 1)))
                    .children(
                        rule.stop_after_match
                            .then(|| self.hint(self.text("命中后停止", "Stops on match"))),
                    ),
            )
            .child(self.hint(format!(
                    "{} · {} · {}",
                    self.text("条件", "Conditions"),
                    i18n.text(if rule.match_kind.eq_ignore_ascii_case("any") {
                        "native.rules.any"
                    } else {
                        "native.rules.all"
                    }),
                    rule.conditions
                        .iter()
                        .map(|c| condition_text(i18n, &c.field, &c.op, &c.value))
                        .collect::<Vec<_>>()
                        .join(" · ")
                )))
            .child(self.hint(format!(
                    "{} · {}",
                    self.text("动作", "Actions"),
                    rule.actions
                        .iter()
                        .map(|a| action_text(i18n, &a.kind, &a.argument, folders, &names))
                        .collect::<Vec<_>>()
                        .join(" · ")
                )));
        let target = crate::views::workspaces::row_target::ToolTarget::new(
            crate::views::workspaces::row_target::ToolObject::LocalRule,
            id.clone(),
            Some(rule.account_id.clone()),
        );
        let scope = crate::views::workspaces::row_target::ToolRowScope::single(target);
        let anchor = crate::views::workspaces::row_target::anchor(
            self.card().max_w(px(ui::WORKSPACE_CONTENT_WIDTH)),
            &scope,
        );
        let menu = self.rule_menu_items(rule, index, writable, cx);
        let more = self.rule_more(&id, &name, menu.clone(), cx);
        div().child(
            self.menu_row(anchor, &scope, name.clone(), menu).child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(crate::theme::SPACING[2]))
                    .child(content)
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(ui::ICON_GROUP_GAP))
                            .child(
                                Switch::new(format!("rule-toggle-{id}"))
                                    .checked(enabled)
                                    .color(rgb(t.primary))
                                    .accessibility_label(toggle_label.clone())
                                    .tooltip(toggle_label)
                                    .disabled(!writable)
                                    .on_change(move |checked, w, cx| {
                                        let _ = toggle_view.update(cx, |this, cx| {
                                            this.change_rule(index, Some(*checked), None, w, cx);
                                        });
                                    }),
                            )
                            .child(
                                self.button(
                                    format!("rule-edit-{id}"),
                                    self.text("编辑", "Edit"),
                                    false,
                                    writable,
                                    move |this, w, cx| {
                                        this.edit_rule(
                                            this.rule.rows.get(index).map(rule_request),
                                            w,
                                            cx,
                                        );
                                    },
                                    cx,
                                )
                                .h(px(ui::ICON_TARGET)),
                            )
                            .child(more),
                    ),
            ),
        )
    }
}
