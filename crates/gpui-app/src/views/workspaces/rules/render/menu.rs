use super::{MailRuleDto, WorkspacesView, rule_request};
use crate::{
    actions::catalog::ActionId as Id,
    views::{
        icons::IconName,
        ui::{
            self,
            context_menu::{Menu, MenuItem},
        },
    },
};
use gpui_kit::{Bounds, Context, Div, ParentElement, Pixels, Stateful, Styled, canvas};
use std::{cell::Cell, rc::Rc};

impl WorkspacesView {
    pub(super) fn rule_more(
        &self,
        id: &str,
        title: &str,
        items: Vec<MenuItem>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = self.snapshot.i18n.text("native.rules.more");
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let measured = Rc::clone(&bounds);
        let control = ui::ghost_icon(
            format!("rule-more-{id}"),
            format!("{label} · {title}"),
            IconName::Ellipsis,
            self.snapshot.theme,
        )
        .relative()
        .child(
            canvas(move |bounds, _, _| measured.set(bounds), |_, (), _, _| {})
                .absolute()
                .inset_0(),
        );
        #[cfg(feature = "ui-harness")]
        let control = control.child(crate::harness::measure_polish_target("b5a-rule-more"));
        let menu = Menu {
            title: title.to_owned(),
            items,
        };
        self.on_control(
            control,
            true,
            move |this, window, cx| {
                let _ = this.shell.update(cx, |shell, cx| {
                    let anchor = bounds.get();
                    shell.open_menu_at(menu.clone(), anchor.center(), Some(anchor), window, cx);
                });
            },
            cx,
        )
    }

    pub(super) fn rule_menu_items(
        &self,
        rule: &MailRuleDto,
        index: usize,
        writable: bool,
        cx: &Context<Self>,
    ) -> Vec<MenuItem> {
        let id = rule.id.clone();
        let apply = id.clone();
        let edit = id.clone();
        let toggle = id.clone();
        let copy = id.clone();
        let name = rule.name.clone();
        let enabled = rule.enabled;
        let mut items = vec![
            self.menu_item(Id::EditRule, writable, cx, move |this, w, cx| {
                let request = this
                    .rule
                    .rows
                    .iter()
                    .find(|rule| rule.id == edit)
                    .map(rule_request);
                if request.is_some() {
                    this.edit_rule(request, w, cx);
                }
            }),
            self.menu_item_with_reason(
                Id::ApplyRule,
                if enabled {
                    (!writable).then(|| self.action_blocked_reason())
                } else {
                    Some(self.text("规则已停用", "This rule is disabled"))
                },
                cx,
                move |this, w, cx| {
                    this.reapply_rule(Some(apply.clone()), w, cx);
                },
            ),
            self.menu_item(
                if enabled {
                    Id::DisableRule
                } else {
                    Id::EnableRule
                },
                writable,
                cx,
                move |this, w, cx| {
                    if let Some(index) = this.rule.rows.iter().position(|rule| rule.id == toggle) {
                        this.change_rule(index, Some(!this.rule.rows[index].enabled), None, w, cx);
                    }
                },
            ),
        ];
        for (action, up) in [(Id::MoveRuleUp, true), (Id::MoveRuleDown, false)] {
            let id = id.clone();
            let reason = if !writable {
                Some(self.action_blocked_reason())
            } else if up && index == 0 {
                Some(self.text("规则已在第一项", "This rule is already first"))
            } else if !up && index + 1 == self.rule.rows.len() {
                Some(self.text("规则已在最后一项", "This rule is already last"))
            } else {
                rule_priority(&self.rule.rows, index, up)
                    .is_none()
                    .then(|| self.text("规则优先级已达上限", "Rule priorities are out of range"))
            };
            items.push(
                self.menu_item_with_reason(action, reason, cx, move |this, w, cx| {
                    if let Some(index) = this.rule.rows.iter().position(|rule| rule.id == id)
                        && let Some(priority) = rule_priority(&this.rule.rows, index, up)
                    {
                        this.change_rule(index, None, Some(priority), w, cx);
                    }
                }),
            );
        }
        items.push(
            self.menu_item(Id::CopyRule, writable, cx, move |this, w, cx| {
                if let Some(mut request) = this
                    .rule
                    .rows
                    .iter()
                    .find(|rule| rule.id == copy)
                    .map(rule_request)
                {
                    request.id = None;
                    request.enabled = false;
                    this.edit_rule(Some(request), w, cx);
                }
            }),
        );
        items.push(
            self.menu_item(Id::DeleteRule, writable, cx, move |this, w, cx| {
                this.delete_rule(id.clone(), name.clone(), w, cx);
            }),
        );
        items
    }
}

fn rule_priority(rules: &[MailRuleDto], index: usize, up: bool) -> Option<i64> {
    if up {
        rules.get(index.checked_sub(1)?)?.priority.checked_sub(1)
    } else {
        rules.get(index + 1)?.priority.checked_add(1)
    }
}
