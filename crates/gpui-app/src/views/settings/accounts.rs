mod rows;

use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use crate::views::{
    icons::{IconName, icon},
    ui,
};
use gpui_kit::{Context, Div, ParentElement, Stateful, Styled, Window, div, px, rgb};
use mailbox_service::{
    account::{
        AccountOnboardingDto, AccountOnboardingRequestDto, account_onboarding_abort,
        account_onboarding_list, account_onboarding_resume, account_remove, account_reorder,
        account_set_status,
    },
    dtos::{AccountRemoveRequestDto, AccountReorderRequestDto, AccountSetStatusRequestDto},
    sync_commands::{AccountSyncRequestDto, account_revalidate},
};

#[derive(Default)]
pub(super) struct Accounts {
    pending: Vec<AccountOnboardingDto>,
    confirm_remove: Option<String>,
    show_wizard: bool,
    receipt: Option<String>,
}

impl SettingsView {
    fn load_onboarding(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "onboarding",
            TaskKind::Read,
            account_onboarding_list,
            window,
            cx,
            |this, rows, _, _| this.form.accounts.pending = rows,
        );
    }

    pub(super) fn accounts_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_shell(window, cx);
        self.load_onboarding(window, cx);
    }

    pub(super) fn accounts_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("onboarding") {
            self.load_onboarding(window, cx);
        }
        let mut page = column().child(self.setting_card(
            "account-change",
            self.local("邮箱账户", "Mail accounts"),
            self.local(
                "管理账户顺序、连接和收发状态。",
                "Manage account order, connections and mail access.",
            ),
            self.account_rows(f32::from(window.viewport_size().width) < 640., cx),
        ));
        if let Some(account) = self.scoped_account.clone() {
            return self.scoped_account_page(account, page, cx);
        }
        let pending = self.pending_rows(cx);
        if !self.form.accounts.pending.is_empty()
            || matches!(
                self.jobs.get("onboarding"),
                Some(super::widgets::Job::Failed(_))
            )
        {
            page = page.child(self.setting_card(
                "onboarding-action",
                self.local("待完成的账户操作", "Pending account setup"),
                self.local(
                    "继续或放弃上次未完成的本机操作。",
                    "Resume or discard an unfinished local operation.",
                ),
                pending,
            ));
        }
        if self.form.accounts.show_wizard {
            page = page.child(self.wizard_page(window, cx));
        }
        page
    }

    pub(super) fn add_account_button(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        (!self.form.accounts.show_wizard).then(|| {
            let t = self.snapshot.theme;
            Self::on_control(
                self.anchor_control(
                    ui::primary_icon(
                        "new-account",
                        self.snapshot.i18n.text("nav.addAccount"),
                        IconName::Plus,
                        t,
                    ),
                    "add-account",
                    cx,
                ),
                |this, _, cx| {
                    this.form.accounts.show_wizard = true;
                    cx.notify();
                },
                cx,
            )
        })
    }

    fn account_icon(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        label: String,
        name: IconName,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        Self::on_control(
            ui::secondary_icon(id, label, name, self.snapshot.theme),
            action,
            cx,
        )
    }

    fn pending_rows(&self, cx: &Context<Self>) -> Div {
        let mut rows = column().child(self.unavailable(
            "onboarding",
            self.button(
                "onboarding-retry",
                self.local("重试读取", "Retry loading"),
                false,
                |this, window, cx| this.load_onboarding(window, cx),
                cx,
            ),
        ));
        for (index, pending) in self.form.accounts.pending.iter().enumerate() {
            let label = self
                .snapshot
                .accounts
                .iter()
                .find(|account| account.account_id == pending.account_id)
                .map_or(pending.account_id.as_str(), |account| {
                    account.email.as_str()
                });
            let mut actions = row();
            for (abort, available) in [(false, pending.can_resume), (true, pending.can_abort)] {
                if !available {
                    continue;
                }
                let account_id = pending.account_id.clone();
                let intent_id = pending.intent_id.clone();
                actions = actions.child(self.button(
                    (if abort { "abort" } else { "resume" }, index),
                    if abort {
                        self.local("放弃", "Discard")
                    } else {
                        self.local("继续", "Resume")
                    },
                    false,
                    move |this, window, cx| {
                        let request = AccountOnboardingRequestDto {
                            account_id: account_id.clone(),
                            intent_id: intent_id.clone(),
                        };
                        this.run(
                            "onboarding-action",
                            TaskKind::Save,
                            async move {
                                if abort {
                                    account_onboarding_abort(request).await
                                } else {
                                    account_onboarding_resume(request).await
                                }
                            },
                            window,
                            cx,
                            |this, result, window, cx| {
                                this.form.accounts.receipt = Some(result.message);
                                this.accounts_changed(window, cx);
                            },
                        );
                    },
                    cx,
                ));
            }
            rows = rows.child(
                div()
                    .child(label.to_owned())
                    .child(self.hint(pending.message.clone()))
                    .child(actions),
            );
        }
        rows
    }

    fn reorder(&mut self, id: &str, destination: usize, window: &Window, cx: &Context<Self>) {
        let mut order: Vec<_> = self
            .snapshot
            .accounts
            .iter()
            .map(|row| row.account_id.clone())
            .collect();
        if let Some(index) = order.iter().position(|key| key == id)
            && destination < order.len()
        {
            order.swap(index, destination);
            self.blocking(
                "account-change",
                TaskKind::Save,
                move || account_reorder(AccountReorderRequestDto { account_ids: order }),
                window,
                cx,
                |this, (), window, cx| this.accounts_changed(window, cx),
            );
        }
    }

    fn revalidate(&mut self, account_id: String, window: &Window, cx: &Context<Self>) {
        let request = AccountSyncRequestDto {
            account_id,
            lookback_days: None,
            history_backfill: false,
            folder_id: None,
            folder_ids: None,
        };
        self.run(
            "account-change",
            TaskKind::Action,
            account_revalidate(request),
            window,
            cx,
            |this, result, window, cx| {
                this.form.accounts.receipt = Some(
                    result
                        .error
                        .unwrap_or_else(|| this.probe_receipt(result.imap_ok, None)),
                );
                this.accounts_changed(window, cx);
            },
        );
    }

    pub(super) fn show_wizard(&mut self) {
        self.form.accounts.show_wizard = true;
    }

    pub(super) fn close_wizard(&mut self) {
        self.form.accounts.show_wizard = false;
    }

    fn account_removal(&self, id: &str, index: usize, name: &str, cx: &Context<Self>) -> Div {
        let remove_id = id.to_owned();
        let theme = self.snapshot.theme;
        row().child(Self::on_control(
            ui::tooltip(
                ui::danger(("account-remove", index), "", theme)
                    .size(px(30.))
                    .px(px(0.))
                    .child(icon(IconName::Trash, 15., theme.danger)),
                format!(
                    "{} · {name}",
                    self.snapshot.i18n.text("native.ui.removeAccount")
                ),
            ),
            move |this, _, cx| {
                this.confirm_account_removal(&remove_id, cx);
            },
            cx,
        ))
    }

    fn confirm_account_removal(&mut self, id: &str, cx: &mut Context<Self>) {
        self.form.accounts.confirm_remove = Some(id.to_owned());
        cx.notify();
    }

    fn account_removal_confirmation(&self, id: &str, cx: &Context<Self>) -> Div {
        let id = id.to_owned();
        let theme = self.snapshot.theme;
        row()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(rgb(theme.secondary))
            .child(self.hint(self.local(
                "删除本机账户、凭据及本机邮件数据？",
                "Remove the local account, credentials and local mail data?",
            )))
            .child(Self::on_control(
                ui::danger(
                    "account-remove-confirm",
                    self.local("确认删除", "Confirm removal"),
                    theme,
                ),
                move |this, window, cx| {
                    let request = AccountRemoveRequestDto {
                        account_id: id.clone(),
                    };
                    this.run(
                        "account-change",
                        TaskKind::Save,
                        account_remove(request),
                        window,
                        cx,
                        |this, _, window, cx| {
                            this.form.accounts.confirm_remove = None;
                            this.accounts_changed(window, cx);
                        },
                    );
                },
                cx,
            ))
            .child(self.button(
                "account-remove-cancel",
                self.local("取消", "Cancel"),
                false,
                |this, _, cx| {
                    this.form.accounts.confirm_remove = None;
                    cx.notify();
                },
                cx,
            ))
    }

    fn account_auth_actions(
        &self,
        account: &super::AccountSummary,
        index: usize,
        cx: &Context<Self>,
    ) -> Div {
        let mut actions = row();
        if account.status == "needs_auth"
            && matches!(
                super::logic::protocol_id(&account.protocol),
                "imap" | "pop3" | "ews"
            )
        {
            let account = account.clone();
            actions = actions.child(self.button(
                ("account-resume", index),
                self.local("继续认证", "Continue authentication"),
                false,
                move |this, w, cx| this.resume_prepared(&account, w, cx),
                cx,
            ));
        }
        if account.status == "pending_cleanup" {
            actions = actions.child(div().size(px(30.)).flex_shrink_0());
        } else {
            let id = account.account_id.clone();
            actions = actions.child(self.account_icon(
                ("account-validate", index),
                format!(
                    "{} · {}",
                    self.snapshot.i18n.text("native.ui.revalidateAccount"),
                    account.email
                ),
                IconName::RotateCw,
                move |this, window, cx| this.revalidate(id.clone(), window, cx),
                cx,
            ));
        }
        actions
    }
}
