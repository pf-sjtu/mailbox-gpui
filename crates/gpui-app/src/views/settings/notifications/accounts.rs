//! 提醒级别和提示音的账户级控件。
use super::{SettingsView, column, row};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

impl SettingsView {
    pub(super) fn notification_accounts(&self, cx: &Context<Self>) -> Div {
        let mut controls = column().child(self.feedback("notification-accounts-load"));
        for (index, account) in self.snapshot.accounts.iter().enumerate() {
            if self
                .scoped_account
                .as_ref()
                .is_some_and(|id| id != &account.account_id)
            {
                continue;
            }
            let Some(pref) = self
                .form
                .notifications
                .accounts
                .iter()
                .find(|pref| pref.account_id == account.account_id)
            else {
                continue;
            };
            let mut modes = row();
            for (i, (mode, title)) in [
                ("banner", self.local("完整提醒", "Full alert")),
                ("count_only", self.local("仅计数", "Count only")),
                ("off", self.local("静默", "Silent")),
            ]
            .into_iter()
            .enumerate()
            {
                let id = account.account_id.clone();
                let sound = pref.sound;
                let choice = self.choice(
                    ("notify-mode", index * 4 + i),
                    title,
                    pref.mode == mode,
                    move |this, w, cx| this.save_account_notification(&id, mode, sound, w, cx),
                    cx,
                );
                modes = modes.child(
                    if pref.mode == mode && (self.scoped_account.is_some() || index == 0) {
                        self.anchor_control(choice, "account-alerts", cx)
                    } else {
                        choice
                    },
                );
            }
            let id = account.account_id.clone();
            let mode = pref.mode.clone();
            let sound = pref.sound;
            let sound_control = Self::on_control(
                crate::views::ui::state_control::switch(
                    ("notify-sound", index),
                    self.local("账户提示音", "Account alert sound"),
                    sound,
                    self.snapshot.theme,
                ),
                move |this, w, cx| this.save_account_notification(&id, &mode, !sound, w, cx),
                cx,
            );
            let actions = column()
                .child(
                    modes
                        .id(("notify-modes", index))
                        .role(gpui_kit::Role::RadioGroup)
                        .aria_label(self.local("提醒级别", "Alert level")),
                )
                .child(sound_control.self_start());
            let global = self.form.notifications.system.as_ref();
            let sound_paused = pref.sound
                && global
                    .is_some_and(|settings| !settings.sound_enabled || !settings.system_enabled);
            let note = sound_paused.then(|| self.hint(self.local(
                "账户提示音已保存，因全局通知或提示音关闭而暂停。",
                "This account’s sound preference is saved and paused because global alerts or sounds are off.",
            )));
            controls = controls.child(
                div()
                    .child(account.email.clone())
                    .child(actions)
                    .children(note),
            );
        }
        controls.child(row().child(self.button(
            "reload-account-notifications",
            self.local("刷新账户偏好", "Refresh account preferences"),
            false,
            |this, window, cx| this.load_notification_accounts(window, cx),
            cx,
        )))
    }
}
