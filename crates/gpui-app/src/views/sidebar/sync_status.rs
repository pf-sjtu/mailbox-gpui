//! 账户头的同步范围、缓存状态和恢复入口。
use crate::{
    theme::{FONT_SIZES, SPACING},
    views::{
        shell::Shell,
        tr,
        ui::{feedback, scroll},
    },
};
#[cfg(feature = "ui-harness")]
use gpui_kit::IntoElement as _;
use gpui_kit::{Context, Div, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb};
use mailbox_service::runtime::{SyncConnection, SyncCoverage, SyncFolderScope};

impl Shell {
    pub(super) fn account_sync_detail(&self, id: &str, cx: &Context<Self>) -> Option<Div> {
        let coverage = self.state.sync_coverage.get(id)?;
        if coverage.retry.is_empty()
            && coverage.connection == SyncConnection::Normal
            && !self.state.sync_errors.contains_key(id)
        {
            return None;
        }
        let key = format!("sync-details-{id}");
        let details = self.sync_details_scroll.get(id);
        let expanded = details.is_some();
        let details_id = id.to_owned();
        let account = id.to_owned();
        let mut state = div()
            .px(px(SPACING[2]))
            .pb(px(SPACING[1]))
            .flex()
            .flex_col()
            .gap(px(SPACING[1]));
        if coverage.connection == SyncConnection::Offline && coverage.cache_readable {
            state = state.child(feedback::inline(
                feedback::Tone::Info,
                tr(
                    self.i18n,
                    "仍可阅读已缓存的邮件",
                    "Cached mail is still available",
                ),
                self.theme,
            ));
        }
        let recover = self.button(
            format!("sync-recover-{id}"),
            if coverage.connection == SyncConnection::NeedsAuth {
                tr(self.i18n, "重新认证", "Reconnect")
            } else {
                tr(self.i18n, "重试", "Retry")
            },
            false,
            move |this, w, cx| {
                if this
                    .state
                    .sync_coverage
                    .get(&account)
                    .is_some_and(|scope| scope.connection == SyncConnection::NeedsAuth)
                {
                    this.open_account_setting(&account, w, cx);
                } else {
                    this.sync_account(Some(&account), w, cx);
                }
            },
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let recover = if coverage.connection == SyncConnection::NeedsAuth {
            crate::harness::control_target("b4-reconnect", recover).into_any_element()
        } else {
            recover.into_any_element()
        };
        state = state.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(SPACING[1]))
                .child(
                    self.button(
                        key.clone(),
                        tr(self.i18n, "同步详情", "Sync details"),
                        false,
                        move |this, _, cx| {
                            if this.sync_details_scroll.remove(&details_id).is_none() {
                                this.open_sync_details(&details_id, cx);
                            }
                            cx.notify();
                        },
                        cx,
                    )
                    .aria_expanded(expanded),
                )
                .child(recover),
        );
        if let Some((focus, handle)) = details {
            state = state
                .child(self.sync_scope_details(id, coverage, focus, handle))
                .child(self.button(
                    format!("sync-settings-{id}"),
                    tr(self.i18n, "收发与提醒设置", "Mail & alerts settings"),
                    false,
                    Self::open_sync_preferences,
                    cx,
                ));
        }
        Some(state)
    }

    pub(crate) fn open_sync_details(&mut self, id: &str, cx: &Context<Self>) {
        self.sync_details_scroll
            .entry(id.to_owned())
            .or_insert_with(|| (cx.focus_handle(), gpui_kit::ScrollHandle::new()));
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_sync_scope_scroll(
        &self,
        id: &str,
    ) -> Option<(gpui_kit::FocusHandle, gpui_kit::ScrollHandle)> {
        self.sync_details_scroll.get(id).cloned()
    }

    fn sync_scope_details(
        &self,
        id: &str,
        coverage: &SyncCoverage,
        focus: &gpui_kit::FocusHandle,
        handle: &gpui_kit::ScrollHandle,
    ) -> Div {
        let label = tr(self.i18n, "最近成功", "Last success");
        let time = coverage
            .last_success_at_epoch_secs
            .and_then(|time| chrono::DateTime::from_timestamp(time, 0))
            .map_or_else(
                || tr(self.i18n, "暂无记录", "No record").to_owned(),
                |time| {
                    time.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M %:z")
                        .to_string()
                },
            );
        let header = div()
            .text_color(rgb(self.theme.muted))
            .child(format!("{label} · {time}"));
        #[cfg(feature = "ui-harness")]
        let header = crate::harness::control_target("b5a-sync-last-success", header);
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING[1]))
            .px(px(SPACING[2]))
            .py(px(SPACING[1]))
            .bg(rgb(self.theme.surface))
            .text_size(px(FONT_SIZES[1]))
            .child(header)
            .child(
                scroll::region(
                    format!("sync-scope-{id}"),
                    self.i18n.text("native.folder.detailsScroll"),
                    focus,
                    handle,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACING[1]))
                        .child(self.sync_folder_group(
                            tr(self.i18n, "已完成", "Completed"),
                            &coverage.completed,
                        ))
                        .child(self.sync_folder_group(
                            tr(self.i18n, "待重试", "Retry pending"),
                            &coverage.retry,
                        )),
                    self.theme,
                )
                .max_h(px(112.)),
            )
    }

    fn sync_folder_group(&self, label: &'static str, items: &[SyncFolderScope]) -> Div {
        let names = if items.is_empty() {
            tr(self.i18n, "无", "None").to_owned()
        } else {
            items
                .iter()
                .map(|item| mailbox_core::decode_imap_utf7(&item.name))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        div()
            .flex()
            .items_start()
            .gap(px(SPACING[2]))
            .min_w_0()
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(self.theme.muted))
                    .child(label),
            )
            .child(div().min_w_0().whitespace_normal().child(names))
    }
}
