use super::{
    SettingsView,
    widgets::{column, row},
};
use crate::views::ui;
use crate::{
    i18n::Locale,
    theme::{ListDensity, SPACING, ThemeMode, ThemePalette},
};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, Role, StatefulInteractiveElement, Styled,
    Toggled, div, px,
};

#[derive(Clone, Copy, Default)]
struct Preference {
    palette: Option<ThemePalette>,
    mode: Option<ThemeMode>,
    density: Option<ListDensity>,
    locale: Option<Locale>,
    mobile: Option<&'static str>,
}

type AppearanceOption = (&'static str, bool, Preference);

impl SettingsView {
    pub(super) fn appearance_page(&self, cx: &Context<Self>) -> Div {
        let mut choices = column();
        let anchors = [
            "appearance-palette",
            "appearance-mode",
            "appearance-density",
            "appearance-mobile",
            "appearance-language",
        ];
        for (index, (title, options)) in self.appearance_options().into_iter().enumerate() {
            let key = anchors[index];
            choices = choices.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACING[0]))
                    .child(title)
                    .child(
                        ui::segmented(self.snapshot.theme)
                            .id(("appearance-group", index))
                            .role(Role::RadioGroup)
                            .aria_label(title)
                            .self_start()
                            .children(options.into_iter().enumerate().map(
                                |(option, (label, selected, value))| {
                                    let choice = ui::segment(
                                        ("appearance", index * 4 + option),
                                        label,
                                        selected,
                                        self.snapshot.theme,
                                    )
                                    .role(Role::RadioButton)
                                    .aria_toggled(if selected {
                                        Toggled::True
                                    } else {
                                        Toggled::False
                                    });
                                    let choice = if selected {
                                        self.anchor_control(choice, key, cx)
                                    } else {
                                        choice
                                    };
                                    Self::on_control(
                                        choice,
                                        move |this, window, cx| {
                                            if this.service.observe_only() {
                                                return;
                                            }
                                            this.with_shell(
                                                window,
                                                cx,
                                                move |shell, window, cx| {
                                                    shell.apply_appearance_from_settings(
                                                        value.palette,
                                                        value.mode,
                                                        value.density,
                                                        value.locale,
                                                        value.mobile.map(str::to_owned),
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            );
                                        },
                                        cx,
                                    )
                                },
                            )),
                    )
                    .child(self.feedback(key)),
            );
        }
        let theme = self.snapshot.theme;
        let samples = row().children((0..6).filter_map(|number| {
            let (color, _) = theme.importance(number)?;
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING[1]))
                    .p(px(SPACING[2]))
                    .child(ui::importance_flag(color))
                    .child(number.to_string()),
            )
        }));
        column()
            .child(self.setting_card(
                "appearance",
                self.local("显示与导航", "Display and navigation"),
                self.local("更改会立即应用到界面。", "Changes apply immediately."),
                choices,
            ))
            .child(self.setting_card(
                "importance-preview",
                self.local("重要度 0–5", "Importance levels 0–5"),
                self.snapshot.i18n.text("native.ui.importancePreview"),
                samples,
            ))
    }

    fn appearance_options(&self) -> [(&'static str, Vec<AppearanceOption>); 5] {
        let snapshot = &self.snapshot;
        let option = Preference::default();
        let [palette, mode] = self.color_options();
        [
            palette,
            mode,
            (
                self.local("列表密度", "List density"),
                vec![
                    (
                        self.local("标准", "Standard"),
                        snapshot.density == ListDensity::Standard,
                        Preference {
                            density: Some(ListDensity::Standard),
                            ..option
                        },
                    ),
                    (
                        self.local("紧凑", "Compact"),
                        snapshot.density == ListDensity::Compact,
                        Preference {
                            density: Some(ListDensity::Compact),
                            ..option
                        },
                    ),
                ],
            ),
            (
                self.local("窄屏导航", "Narrow navigation"),
                vec![
                    (
                        self.local("标签栏", "Tabs"),
                        snapshot.mobile_navigation == "tabs",
                        Preference {
                            mobile: Some("tabs"),
                            ..option
                        },
                    ),
                    (
                        self.local("抽屉", "Drawer"),
                        snapshot.mobile_navigation == "drawer",
                        Preference {
                            mobile: Some("drawer"),
                            ..option
                        },
                    ),
                ],
            ),
            (
                self.local("语言", "Language"),
                vec![
                    (
                        "简体中文",
                        snapshot.i18n.locale() == Locale::ZhCn,
                        Preference {
                            locale: Some(Locale::ZhCn),
                            ..option
                        },
                    ),
                    (
                        "English",
                        snapshot.i18n.locale() == Locale::EnUs,
                        Preference {
                            locale: Some(Locale::EnUs),
                            ..option
                        },
                    ),
                ],
            ),
        ]
    }

    fn color_options(&self) -> [(&'static str, Vec<AppearanceOption>); 2] {
        let snapshot = &self.snapshot;
        let option = Preference::default();
        [
            (
                self.local("配色", "Palette"),
                vec![
                    (
                        self.local("砂石石墨", "Sand and graphite"),
                        snapshot.palette == ThemePalette::SandGraphite,
                        Preference {
                            palette: Some(ThemePalette::SandGraphite),
                            ..option
                        },
                    ),
                    (
                        self.local("暖陶土", "Terracotta"),
                        snapshot.palette == ThemePalette::Anthropic,
                        Preference {
                            palette: Some(ThemePalette::Anthropic),
                            ..option
                        },
                    ),
                ],
            ),
            (
                self.local("明暗模式", "Color mode"),
                vec![
                    (
                        self.local("跟随系统", "System"),
                        snapshot.mode == ThemeMode::System,
                        Preference {
                            mode: Some(ThemeMode::System),
                            ..option
                        },
                    ),
                    (
                        self.local("浅色", "Light"),
                        snapshot.mode == ThemeMode::Light,
                        Preference {
                            mode: Some(ThemeMode::Light),
                            ..option
                        },
                    ),
                    (
                        self.local("深色", "Dark"),
                        snapshot.mode == ThemeMode::Dark,
                        Preference {
                            mode: Some(ThemeMode::Dark),
                            ..option
                        },
                    ),
                ],
            ),
        ]
    }
}
