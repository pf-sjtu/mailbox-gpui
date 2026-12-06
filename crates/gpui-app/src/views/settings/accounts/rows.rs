//! 可扫描的账户信息行及状态徽标。
use super::{AccountSetStatusRequestDto, SettingsView, TaskKind, account_set_status, column, row};
use crate::{
    actions::catalog::ActionId,
    views::{
        icons::IconName,
        ui::{
            self,
            context_menu::{Menu, MenuItem, dropdown},
        },
    },
};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, rgb,
};

const REORDER: [(ActionId, &str); 2] = [
    (ActionId::MoveAccountUp, "native.ui.accountAlreadyFirst"),
    (ActionId::MoveAccountDown, "native.ui.accountAlreadyLast"),
];

impl SettingsView {
    #[allow(clippy::too_many_lines, reason = "账户信息和合法操作按卡片顺序放置")]
    pub(super) fn account_rows(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let mut rows = column();
        if let Some(receipt) = &self.form.accounts.receipt {
            rows = rows.child(self.hint(receipt.clone()));
        }
        if self.snapshot.accounts.is_empty() {
            rows = rows.child(self.hint(self.local("尚未添加账户", "No accounts added")));
        }
        for (index, account) in self.snapshot.accounts.iter().enumerate() {
            if self
                .scoped_account
                .as_ref()
                .is_some_and(|id| id != &account.account_id)
            {
                continue;
            }
            let id = &account.account_id;
            let state = match account.status.as_str() {
                "active" => self.local("已启用", "Active"),
                "disabled" => self.local("已停用", "Disabled"),
                "needs_auth" => self.local("待认证", "Needs authentication"),
                "error" => self.local("连接异常", "Connection error"),
                "pending_cleanup" => self.local("待清理", "Pending cleanup"),
                _ => account.status.as_str(),
            };
            let t = self.snapshot.theme;
            let i18n = self.snapshot.i18n;
            let protocol = super::super::logic::protocol_id(&account.protocol).to_uppercase();
            let auth = match account.auth_type.to_ascii_lowercase().as_str() {
                "password" => i18n.text("native.ui.passwordAuth"),
                "oauth2" => "OAuth 2.0",
                _ => &account.auth_type,
            };
            let name = if account.display_name.trim().is_empty() {
                &account.email
            } else {
                &account.display_name
            };
            let labels = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(ui::badge(protocol, t.muted, t))
                .child(ui::badge(auth.to_owned(), t.muted, t))
                .child(ui::badge(
                    state.to_owned(),
                    match account.status.as_str() {
                        "active" => t.success,
                        "needs_auth" | "error" | "pending_cleanup" => t.warning,
                        _ => t.muted,
                    },
                    t,
                ))
                .when(account.policy_read_only, |row| {
                    row.child(ui::badge(i18n.text("native.ui.readOnly"), t.muted, t))
                })
                .when(account.receive_only, |row| {
                    row.child(ui::badge(i18n.text("native.ui.receiveOnly"), t.muted, t))
                });
            let status_id = id.clone();
            let active = account.status == "active";
            let mut actions = row();
            if matches!(account.status.as_str(), "active" | "disabled") {
                actions = actions.child(self.account_icon(
                    ("account-status", index),
                    format!(
                        "{} · {}",
                        i18n.text(if active {
                            "native.ui.disableAccount"
                        } else {
                            "native.ui.enableAccount"
                        }),
                        account.email
                    ),
                    if active {
                        IconName::PowerOff
                    } else {
                        IconName::Power
                    },
                    move |this, window, cx| {
                        let request = AccountSetStatusRequestDto {
                            account_id: status_id.clone(),
                            status: if active { "disabled" } else { "active" }.to_owned(),
                        };
                        this.blocking(
                            "account-change",
                            TaskKind::Save,
                            move || account_set_status(request),
                            window,
                            cx,
                            |this, _, window, cx| this.accounts_changed(window, cx),
                        );
                    },
                    cx,
                ));
            } else {
                actions = actions.child(div().size(px(30.)).flex_shrink_0());
            }
            actions = actions.child(self.account_auth_actions(account, index, cx));
            let destinations = [
                index.checked_sub(1),
                (index + 1 < self.snapshot.accounts.len()).then_some(index + 1),
            ];
            if narrow {
                actions = actions.child(self.account_more(index, id, name, destinations, cx));
            } else {
                let mut reorder = row().gap(px(ui::ICON_GROUP_GAP));
                for (direction, ((action, reason), destination)) in
                    REORDER.into_iter().zip(destinations).enumerate()
                {
                    let spec = action.spec();
                    let label = format!("{} · {}", spec.label(i18n), account.email);
                    let label = if destination.is_some() {
                        label
                    } else {
                        format!("{label} · {}", i18n.text(reason))
                    };
                    let control = ui::secondary_icon(
                        ("account-reorder", index * 2 + direction),
                        label,
                        spec.icon,
                        t,
                    );
                    reorder = reorder.child(if let Some(destination) = destination {
                        let id = id.clone();
                        Self::on_control(
                            control.tab_index(0),
                            move |this, window, cx| this.reorder(&id, destination, window, cx),
                            cx,
                        )
                    } else {
                        control
                            .tab_stop(false)
                            .opacity(0.45)
                            .cursor_not_allowed()
                            .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                    });
                }
                actions = actions.child(reorder).child(self.account_removal(
                    id,
                    index,
                    &account.email,
                    cx,
                ));
            }
            let card = div()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(if narrow { 6. } else { 12. }))
                .py(px(10.))
                .border_t_1()
                .border_color(rgb(t.border_soft))
                .child(ui::avatar(name, if narrow { 30. } else { 36. }, t))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(90.))
                        .flex()
                        .flex_col()
                        .child(self.account_identity(id, name, &account.email))
                        .child(labels),
                )
                .child(actions.flex_shrink_0().justify_end())
                .when(self.scoped_account.is_none(), |card| {
                    let detail = self.button(
                        ("account-details", index),
                        self.local("详情", "Details"),
                        false,
                        {
                            let id = id.clone();
                            move |this, _, cx| {
                                this.scoped_account =
                                    (this.scoped_account.as_ref() != Some(&id)).then(|| id.clone());
                                cx.notify();
                            }
                        },
                        cx,
                    );
                    card.child(if index == 0 {
                        self.anchor_control(detail, "account-details", cx)
                    } else {
                        detail
                    })
                })
                .when(self.scoped_account.is_some(), |card| {
                    card.child(self.anchor_control(
                        self.button(
                            "account-profile-return",
                            self.local("账户列表", "Account list"),
                            false,
                            |this, _, cx| {
                                this.scoped_account = None;
                                cx.notify();
                            },
                            cx,
                        ),
                        "account-details",
                        cx,
                    ))
                });
            rows = rows.child(div().min_w_0().child(card).when(
                self.form.accounts.confirm_remove.as_deref() == Some(id),
                |card| card.child(self.account_removal_confirmation(id, cx)),
            ));
        }
        rows
    }

    fn account_more(
        &self,
        index: usize,
        id: &str,
        name: &str,
        destinations: [Option<usize>; 2],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = id.to_owned();
        let name = name.to_owned();
        let view = cx.weak_entity();
        let i18n = self.snapshot.i18n;
        let hint = i18n
            .text("native.ui.accountActions")
            .replace("{name}", &name);
        let mut items: Vec<_> = REORDER
            .into_iter()
            .zip(destinations)
            .map(|((action, reason), destination)| {
                let (view, id) = (view.clone(), id.clone());
                MenuItem::action(action, i18n, move |_, w, cx| {
                    if let Some(destination) = destination {
                        let _ = view.update(cx, |this, cx| this.reorder(&id, destination, w, cx));
                    }
                })
                .disabled_if(destination.is_none(), i18n.text(reason))
            })
            .collect();
        items.push(MenuItem::action(
            ActionId::RemoveAccount,
            i18n,
            move |_, _, cx| {
                let _ = view.update(cx, |this, cx| this.confirm_account_removal(&id, cx));
            },
        ));
        let button = dropdown(
            ("account-more-anchor", index),
            ui::secondary_icon(
                ("account-more", index),
                hint,
                IconName::Ellipsis,
                self.snapshot.theme,
            ),
            Menu { title: name, items },
            self.shell.clone(),
        );
        #[cfg(feature = "ui-harness")]
        let button = if index == 0 {
            crate::harness::control_target("account-more", button).into_any_element()
        } else {
            button.into_any_element()
        };
        button
    }

    fn account_identity(&self, id: &str, name: &str, email: &str) -> gpui_kit::Stateful<Div> {
        let t = self.snapshot.theme;
        let same = name.trim().eq_ignore_ascii_case(email.trim());
        let line = |value: &str| div().child(value.to_owned());
        ui::tooltip(
            div()
                .id(format!("account-identity-{id}"))
                .tab_stop(true)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .truncate()
                .focus_visible(move |el| el.whitespace_normal().border_color(rgb(t.ring)))
                .child(line(name).font_weight(FontWeight::SEMIBOLD))
                .when(!same, |el| {
                    el.child(
                        line(email)
                            .text_size(px(crate::theme::FONT_SIZES[1]))
                            .text_color(rgb(t.muted)),
                    )
                }),
            if same {
                email.to_owned()
            } else {
                format!("{name} · {email}")
            },
        )
    }
}
