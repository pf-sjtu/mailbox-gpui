//! 四态配色和布局偏好的即时应用与持久保存。
use super::{Pane, shell::Shell};
use crate::{
    i18n::{I18n, Locale},
    state::native_preferences::NativePreferences,
    theme::{ListDensity, ThemeMode, ThemePalette},
};
use gpui_kit::{Context, Window};
use mailbox_core::ThemePreferenceDto;
use mailbox_service::system::{layout_preference_set, theme_preference_set};

impl Shell {
    pub(super) fn persist_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.persist_theme_for(None, window, cx);
    }

    pub(super) fn persist_theme_for(
        &mut self,
        key: Option<&'static str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_theme(window, cx);
        let dto = ThemePreferenceDto {
            palette: if self.palette == ThemePalette::Anthropic {
                "anthropic"
            } else {
                "sand_graphite"
            }
            .to_owned(),
            mode: match self.mode {
                ThemeMode::Light => "light",
                ThemeMode::Dark => "dark",
                ThemeMode::System => "system",
            }
            .to_owned(),
        };
        self.join(
            self.service.blocking(move || theme_preference_set(dto)),
            window,
            cx,
            move |this, result, _, cx| this.receipt_preference(key, result, cx),
        );
    }

    pub(super) fn toggle_pane(&mut self, pane: Pane, window: &Window, cx: &mut Context<Self>) {
        self.layout.toggle(pane);
        let pref = self.layout.preference();
        self.join(
            self.service.blocking(move || layout_preference_set(pref)),
            window,
            cx,
            Self::preference_result,
        );
        cx.notify();
    }

    fn preference_result<T>(
        &mut self,
        result: Result<T, String>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = result {
            self.report(error, cx);
        }
    }

    pub(super) fn set_density(
        &mut self,
        density: ListDensity,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.density = density;
        self.apply_theme(window, cx);
    }

    pub(super) fn set_language_for(
        &mut self,
        locale: Locale,
        key: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.i18n = I18n::new(locale);
        self.localize_inputs(window, cx);
        self.persist_native_for(key, window, cx);
        cx.notify();
    }

    pub(super) fn localize_inputs(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| {
            input.set_placeholder(self.i18n.text("native.shell.search"), window, cx);
        });
        self.find.update(cx, |input, cx| {
            input.set_placeholder(self.i18n.text("native.reader.search"), window, cx);
        });
    }

    pub(super) fn persist_native(&self, window: &Window, cx: &Context<Self>) {
        self.persist_native_for(None, window, cx);
    }

    pub(super) fn persist_native_for(
        &self,
        key: Option<&'static str>,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if self.service.observe_only() {
            return;
        }
        let mut pref = NativePreferences::from_window(
            self.i18n.locale(),
            self.density,
            self.layout.width(Pane::Sidebar),
            self.layout.width(Pane::List),
            self.account_order.clone(),
            (self.folder_sort, self.search_sort),
        );
        pref.outbox_sort = self.outbox_ui.sort;
        pref.pinned_tool = self
            .pinned_tool
            .and_then(super::shell_tools::tool)
            .map(|tool| tool.key.to_owned());
        let seq = NativePreferences::sequence();
        self.join(
            self.service.blocking(move || pref.write(seq)),
            window,
            cx,
            move |this, result, _, cx| this.receipt_preference(key, result, cx),
        );
    }

    pub(super) fn receipt_preference<T>(
        &mut self,
        key: Option<&'static str>,
        result: Result<T, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = key {
            self.settings_view.update(cx, |view, cx| {
                view.preference_saved(key, result.as_ref().map(|_| ()).map_err(Clone::clone), cx);
            });
        }
        if let Err(error) = result {
            self.report(error, cx);
        }
    }
}
