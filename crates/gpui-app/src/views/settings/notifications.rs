mod accounts;

use super::{
    SettingsView,
    widgets::{TaskKind, column, command_error, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_core::NotificationSettings;
use mailbox_service::{
    config_commands::{
        NotificationSettingsSetRequestDto, notification_settings_get, notification_settings_set,
    },
    dtos::{
        DoNotDisturbScheduleDto, NotificationPreferenceDto,
        NotificationPreferenceEffectiveRequestDto, NotificationPreferenceUpsertRequestDto,
    },
    notifications::{
        do_not_disturb_get, do_not_disturb_upsert, notification_preference_effective,
        notification_preference_upsert,
    },
};

#[derive(Default)]
pub(super) struct Notifications {
    system: Option<NotificationSettings>,
    dnd: Option<DoNotDisturbScheduleDto>,
    accounts: Vec<NotificationPreferenceDto>,
}

impl SettingsView {
    fn load_notifications(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "notification-load",
            TaskKind::Read,
            || {
                Ok((
                    notification_settings_get().map_err(command_error)?,
                    do_not_disturb_get()?,
                ))
            },
            window,
            cx,
            |this, (settings, dnd), window, cx| {
                this.form.notifications.system = Some(settings);
                this.set_field("dnd-start", time_text(dnd.start_minute), window, cx);
                this.set_field("dnd-end", time_text(dnd.end_minute), window, cx);
                this.form.notifications.dnd = Some(dnd);
            },
        );
    }

    fn load_notification_accounts(&mut self, window: &Window, cx: &Context<Self>) {
        let ids: Vec<_> = self
            .snapshot
            .accounts
            .iter()
            .map(|account| account.account_id.clone())
            .collect();
        self.blocking(
            "notification-accounts-load",
            TaskKind::Read,
            move || {
                ids.into_iter()
                    .map(|account_id| {
                        notification_preference_effective(
                            NotificationPreferenceEffectiveRequestDto {
                                account_id,
                                folder_id: None,
                            },
                        )
                    })
                    .collect()
            },
            window,
            cx,
            |this, values, _, _| this.form.notifications.accounts = values,
        );
    }

    pub(super) fn notifications_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.jobs.contains_key("notification-load") {
            self.load_notifications(window, cx);
        }
        if !self.jobs.contains_key("notification-accounts-load") {
            self.load_notification_accounts(window, cx);
        }
        let system = self.form.notifications.system.as_ref().map_or_else(
            || {
                self.unavailable(
                    "notification-load",
                    self.button(
                        "notif-load-retry",
                        self.local("重试读取", "Retry loading"),
                        false,
                        |this, w, cx| this.load_notifications(w, cx),
                        cx,
                    ),
                )
            },
            |config| {
                row()
                    .child(self.toggle(
                        "notification-system",
                        self.local("系统通知", "System notifications"),
                        config.system_enabled,
                        |this, w, cx| this.change_system_notification(false, w, cx),
                        cx,
                    ))
                    .child(self.toggle(
                        "notification-sound",
                        self.local("系统提示音", "System sounds"),
                        config.sound_enabled,
                        |this, w, cx| this.change_system_notification(true, w, cx),
                        cx,
                    ))
            },
        );
        let dnd = self.dnd_controls(window, cx);
        column()
            .child(self.setting_card(
                "notification-system-save",
                self.local("桌面提醒", "Desktop alerts"),
                self.local(
                    "控制所有账户的 Windows 新邮件提醒。",
                    "Controls Windows new-mail alerts for all accounts.",
                ),
                system,
            ))
            .child(self.setting_card(
                "dnd-save",
                self.local("免打扰", "Do not disturb"),
                self.local(
                    "使用本地时间。结束时间较早时自动跨午夜。",
                    "Uses local time and spans midnight when the end is earlier.",
                ),
                dnd,
            ))
            .child(self.setting_card(
                "notification-account-save",
                self.local("账户提醒方式", "Alerts by account"),
                self.local(
                    "VIP 由发件人优先规则决定。",
                    "VIP status is determined by sender priority rules.",
                ),
                self.notification_accounts(cx),
            ))
    }

    fn change_system_notification(&mut self, sound: bool, window: &Window, cx: &Context<Self>) {
        let Some(mut preference) = self.form.notifications.system.clone() else {
            return;
        };
        if sound {
            preference.sound_enabled = !preference.sound_enabled;
        } else {
            preference.system_enabled = !preference.system_enabled;
        }
        self.blocking(
            "notification-system-save",
            TaskKind::Save,
            move || {
                notification_settings_set(NotificationSettingsSetRequestDto {
                    preference,
                    migrate_only: false,
                })
                .map_err(command_error)
            },
            window,
            cx,
            |this, saved, _, _| this.form.notifications.system = Some(saved),
        );
    }

    fn dnd_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(dnd) = &self.form.notifications.dnd else {
            return self.feedback("notification-load");
        };
        let enabled = dnd.enabled;
        let bypass = !dnd.suppress_vip.unwrap_or(false);
        let start = self.field(
            "dnd-start",
            self.local("开始（HH:MM）", "Start (HH:MM)"),
            false,
            window,
            cx,
        );
        let end = self.field(
            "dnd-end",
            self.local("结束（HH:MM）", "End (HH:MM)"),
            false,
            window,
            cx,
        );
        column()
            .child(
                row()
                    .child(self.toggle(
                        "dnd-enabled",
                        self.local("免打扰", "Do not disturb"),
                        enabled,
                        |this, _, cx| {
                            if let Some(dnd) = &mut this.form.notifications.dnd {
                                dnd.enabled = !dnd.enabled;
                            }
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.toggle(
                        "dnd-vip",
                        self.local("VIP 跳过免打扰", "Allow VIP alerts"),
                        bypass,
                        |this, _, cx| {
                            if let Some(dnd) = &mut this.form.notifications.dnd {
                                dnd.suppress_vip = Some(!dnd.suppress_vip.unwrap_or(false));
                            }
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .child(row().child(start).child(end))
            .child(
                row()
                    .child(self.button(
                        "dnd-save-button",
                        self.local("保存时段", "Save schedule"),
                        true,
                        Self::save_dnd,
                        cx,
                    ))
                    .child(self.feedback("dnd-save")),
            )
    }

    pub(super) fn save_dnd(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dnd) = self.form.notifications.dnd.as_ref() else {
            return;
        };
        let (Some(start_minute), Some(end_minute)) = (
            time_minutes(&self.value("dnd-start", cx)),
            time_minutes(&self.value("dnd-end", cx)),
        ) else {
            return self.fail(
                "dnd-save",
                self.local(
                    "请输入 00:00 至 23:59 的时间",
                    "Enter times from 00:00 to 23:59",
                ),
                cx,
            );
        };
        let request = DoNotDisturbScheduleDto {
            enabled: dnd.enabled,
            start_minute,
            end_minute,
            suppress_vip: dnd.suppress_vip,
        };
        self.blocking(
            "dnd-save",
            TaskKind::Save,
            move || do_not_disturb_upsert(request),
            window,
            cx,
            |this, result, _, _| this.form.notifications.dnd = Some(result),
        );
    }

    fn save_account_notification(
        &mut self,
        account: &str,
        mode: &str,
        sound: bool,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let request = NotificationPreferenceUpsertRequestDto {
            account_id: account.to_owned(),
            folder_id: None,
            mode: mode.to_owned(),
            sound: Some(sound),
        };
        self.blocking(
            "notification-account-save",
            TaskKind::Save,
            move || notification_preference_upsert(request),
            window,
            cx,
            |this, pref, _, _| {
                if let Some(current) = this
                    .form
                    .notifications
                    .accounts
                    .iter_mut()
                    .find(|current| current.account_id == pref.account_id)
                {
                    *current = pref;
                }
            },
        );
    }
}

fn time_text(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn time_minutes(text: &str) -> Option<u16> {
    let (hour, minute) = text.trim().split_once(':')?;
    let hour = hour.parse::<u16>().ok()?;
    let minute = minute.parse::<u16>().ok()?;
    (hour < 24 && minute < 60).then(|| hour * 60 + minute)
}
