use super::{
    SettingsView,
    widgets::{TaskKind, column, command_error, row},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Window};
use mailbox_core::SyncPreferences;
use mailbox_service::{
    config_commands::{
        StorageCacheConfigDto, SyncPreferencesSetRequestDto, storage_cache_config_get,
        storage_cache_config_set, sync_preferences_get, sync_preferences_set,
    },
    maintenance::{MaintenanceReportDto, StorageUsageDto, storage_maintenance_run, storage_usage},
    runtime::RuntimeSnapshot,
    tray::AutostartStatusDto,
};

#[derive(Default)]
pub(super) struct Sync {
    pub(super) pref: Option<SyncPreferences>,
    pub(super) cache: Option<StorageCacheConfigDto>,
    usage: Option<StorageUsageDto>,
    pub(super) autostart: Option<AutostartStatusDto>,
    pub(super) runtime: Option<RuntimeSnapshot>,
    confirm: bool,
    summary: Option<MaintenanceReportDto>,
}

impl SettingsView {
    fn load_sync(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "sync-load",
            TaskKind::Read,
            || {
                Ok((
                    sync_preferences_get().map_err(command_error)?,
                    storage_cache_config_get().map_err(command_error)?,
                ))
            },
            window,
            cx,
            |this, (prefs, cache), window, cx| {
                this.set_field(
                    "sync-minutes",
                    prefs.poll_interval_minutes.to_string(),
                    window,
                    cx,
                );
                this.set_field(
                    "sync-days",
                    prefs.default_lookback_days.to_string(),
                    window,
                    cx,
                );
                this.set_field(
                    "storage-limit",
                    super::storage_units::format_quota(cache.body_cache_max_bytes),
                    window,
                    cx,
                );
                this.form.sync.pref = Some(prefs);
                this.form.sync.cache = Some(cache);
            },
        );
    }

    fn load_usage(&mut self, window: &Window, cx: &Context<Self>) {
        self.run(
            "usage",
            TaskKind::Read,
            storage_usage(None),
            window,
            cx,
            |this, value, _, _| this.form.sync.usage = Some(value),
        );
    }

    pub(super) fn sync_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("sync-load") {
            self.load_sync(window, cx);
        }
        let preferences = self.sync_preferences(window, cx);
        column().child(self.setting_card(
            "sync-save",
            self.local("收信计划", "Mail sync"),
            self.local(
                "历史范围适用于新增账户。",
                "The history range applies to new accounts.",
            ),
            preferences,
        ))
    }

    pub(super) fn storage_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("sync-load") {
            self.load_sync(window, cx);
        }
        if !self.jobs.contains_key("usage") {
            self.load_usage(window, cx);
        }
        let controls = self.storage_controls(window, cx);
        self.setting_card(
            "storage-maintenance",
            self.local("本机存储", "Local storage"),
            self.local(
                "正文缓存只逐出可重新下载的内容。",
                "Only downloadable message bodies can be evicted.",
            ),
            controls,
        )
    }

    fn sync_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(pref) = &self.form.sync.pref else {
            return self.unavailable(
                "sync-load",
                self.button(
                    "sync-retry",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, window, cx| this.load_sync(window, cx),
                    cx,
                ),
            );
        };
        let toggles = row()
            .child(self.toggle(
                "sync-auto",
                self.local("自动同步", "Auto sync"),
                pref.auto_sync_enabled,
                |this, _, cx| {
                    if let Some(pref) = &mut this.form.sync.pref {
                        pref.auto_sync_enabled = !pref.auto_sync_enabled;
                    }
                    cx.notify();
                },
                cx,
            ))
            .child(self.toggle(
                "sync-subscribed",
                self.local("仅订阅文件夹", "Subscribed folders only"),
                pref.sync_subscribed_only,
                |this, _, cx| {
                    if let Some(pref) = &mut this.form.sync.pref {
                        pref.sync_subscribed_only = !pref.sync_subscribed_only;
                    }
                    cx.notify();
                },
                cx,
            ));
        let minutes = self.field(
            "sync-minutes",
            self.local("轮询间隔（分钟）", "Polling interval (minutes)"),
            false,
            window,
            cx,
        );
        let days = self.field(
            "sync-days",
            self.local("回溯天数", "History (days)"),
            false,
            window,
            cx,
        );
        column()
            .child(toggles)
            .child(row().child(minutes).child(days))
            .child(
                row()
                    .child(self.button(
                        "sync-save-button",
                        self.local("保存同步设置", "Save sync preferences"),
                        true,
                        Self::save_sync,
                        cx,
                    ))
                    .child(self.feedback("sync-save")),
            )
    }

    pub(super) fn save_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut preference) = self.form.sync.pref.clone() else {
            return;
        };
        let Some(minutes) = self.number("sync-minutes", "sync-save", cx) else {
            return;
        };
        let Some(days) = self.number("sync-days", "sync-save", cx) else {
            return;
        };
        preference.poll_interval_minutes = minutes;
        preference.default_lookback_days = days;
        self.blocking(
            "sync-save",
            TaskKind::Save,
            move || {
                sync_preferences_set(SyncPreferencesSetRequestDto {
                    preference,
                    migrate_only: false,
                })
                .map_err(command_error)
            },
            window,
            cx,
            |this, saved, window, cx| {
                this.set_field(
                    "sync-minutes",
                    saved.poll_interval_minutes.to_string(),
                    window,
                    cx,
                );
                this.set_field(
                    "sync-days",
                    saved.default_lookback_days.to_string(),
                    window,
                    cx,
                );
                this.form.sync.pref = Some(saved);
            },
        );
    }

    fn storage_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut controls = column()
            .child(self.feedback("usage"))
            .child(self.feedback("cache-save"));
        if let Some(usage) = &self.form.sync.usage {
            controls = controls.child(self.hint(format!(
                "{} {} · {} {} · {} {} · WAL {}",
                self.local("正文", "Bodies"),
                super::storage_units::display_bytes(usage.body_cache_bytes),
                self.local("数据库", "Database"),
                super::storage_units::display_bytes(usage.database_bytes),
                self.local("附件和正文文件", "Blob files"),
                super::storage_units::display_bytes(usage.blobs_bytes),
                super::storage_units::display_bytes(usage.wal_bytes)
            )));
        }
        if self.form.sync.cache.is_some() {
            let action = self.button(
                "cache-save-button",
                self.local("保存配额", "Save limit"),
                false,
                Self::save_quota,
                cx,
            );
            #[cfg(feature = "ui-harness")]
            let action = crate::harness::control_target("cache-save-button", action);
            controls = controls.child(self.field_with_action(
                "storage-limit",
                self.local(
                    "正文配额（如 2 GiB，0 关闭逐出）",
                    "Body cache limit (e.g. 2 GiB, 0 disables eviction)",
                ),
                action.into_any_element(),
                window,
                cx,
            ));
        }
        controls.child(self.maintenance_controls(cx))
    }

    pub(super) fn save_quota(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body_cache_max_bytes) =
            super::storage_units::parse_quota(&self.value("storage-limit", cx))
        else {
            return self.fail(
                "cache-save",
                self.local(
                    "请输入带单位的配额，例如 512 MiB 或 2 GiB。",
                    "Enter a quota with a unit, such as 512 MiB or 2 GiB.",
                ),
                cx,
            );
        };
        self.blocking(
            "cache-save",
            TaskKind::Save,
            move || {
                storage_cache_config_set(StorageCacheConfigDto {
                    body_cache_max_bytes,
                })
                .map_err(command_error)
            },
            window,
            cx,
            |this, saved, _, _| this.form.sync.cache = Some(saved),
        );
    }

    fn maintenance_controls(&self, cx: &Context<Self>) -> Div {
        let mut controls = column();
        let mut actions = row().child(self.button(
            "usage-refresh",
            self.local("刷新用量", "Refresh usage"),
            false,
            |this, window, cx| this.load_usage(window, cx),
            cx,
        ));
        if self.form.sync.confirm {
            controls = controls.child(self.hint(self.local(
                "此操作按当前留存策略清理过期垃圾邮件、回收站邮件和可回收文件。",
                "Maintenance removes expired junk, trash and reclaimable files under your retention policy.")));
            actions = actions
                .child(self.button(
                    "storage-confirm",
                    self.local("确认维护", "Run maintenance"),
                    true,
                    |this, window, cx| {
                        this.run(
                            "storage-maintenance",
                            TaskKind::Action,
                            storage_maintenance_run(),
                            window,
                            cx,
                            |this, report, window, cx| {
                                this.form.sync.confirm = false;
                                this.form.sync.summary = Some(report);
                                this.load_usage(window, cx);
                            },
                        );
                    },
                    cx,
                ))
                .child(self.button(
                    "storage-cancel",
                    self.local("返回", "Back"),
                    false,
                    |this, _, cx| {
                        this.form.sync.confirm = false;
                        cx.notify();
                    },
                    cx,
                ));
        } else {
            actions = actions.child(self.button(
                "storage-run",
                self.local("存储维护…", "Storage maintenance…"),
                false,
                |this, _, cx| {
                    this.form.sync.confirm = true;
                    cx.notify();
                },
                cx,
            ));
        }
        if let Some(report) = &self.form.sync.summary {
            controls = controls.child(self.hint(format!(
                "{} {} · {} {} · {} {} · {} {}",
                self.local("垃圾邮件", "Junk"),
                report.junk_deleted,
                self.local("回收站", "Trash"),
                report.trash_deleted,
                self.local("邮件文件", "Blob files"),
                report.blobs_deleted,
                self.local("孤立文件", "Orphans"),
                report.orphan_deleted
            )));
        }
        controls.child(actions)
    }
}
