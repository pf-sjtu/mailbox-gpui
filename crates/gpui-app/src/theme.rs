//! 邮箱色板与原生控件的语义映射。

mod palettes;

use gpui_kit::component::{Theme, ThemeColor, ThemeMode as ComponentMode};
use gpui_kit::{App, Hsla, WindowAppearance, px, rgb};
use palettes::PALETTES;

/// 主色板。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemePalette {
    /// 暖砂浅色和纯黑石墨深色。
    #[default]
    SandGraphite,
    /// 奶油浅色和暖陶土深色。
    Anthropic,
}

/// 明暗模式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeMode {
    /// 固定浅色。
    Light,
    /// 固定深色。
    Dark,
    /// 跟随 Windows 窗口外观。
    #[default]
    System,
}

/// 列表和相邻控件的密度。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ListDensity {
    /// 30 像素控件。
    Compact,
    /// 34 像素控件。
    #[default]
    Standard,
}

impl ListDensity {
    /// 返回控件高度。
    #[must_use]
    pub const fn control_height(self) -> f32 {
        match self {
            Self::Compact => 30.,
            Self::Standard => 34.,
        }
    }
}

/// CSS 的统一字号刻度。
pub const FONT_SIZES: [f32; 7] = [11., 12., 13., 14., 16., 17., 24.];
/// CSS 的统一间距刻度。
pub const SPACING: [f32; 8] = [4., 6., 8., 10., 12., 16., 20., 24.];
/// CSS 的统一圆角刻度。
pub const RADII: [f32; 4] = [6., 8., 12., 999.];

/// 以 sRGB 颜色和独立不透明度保存 CSS 混色。
#[derive(Clone, Copy, Debug)]
pub struct AlphaColor {
    /// 六位 sRGB 色值。
    pub rgb: u32,
    /// 0 到 1 的不透明度。
    pub opacity: f32,
}

impl AlphaColor {
    /// 转为 GPUI 使用的颜色，保留 CSS 的透明度。
    #[must_use]
    pub fn hsla(self) -> Hsla {
        let mut color = Hsla::from(rgb(self.rgb));
        color.a = self.opacity;
        color
    }
}

/// 四态解析结果。普通颜色为六位 sRGB 值。
#[derive(Clone, Copy, Debug)]
pub struct MailboxTheme {
    /// 当前是否为深色。
    pub dark: bool,
    /// 当前控件密度。
    pub density: ListDensity,
    /// 页面底色。
    pub background: u32,
    /// 面板。
    pub surface: u32,
    /// 浮层。
    pub surface_raised: u32,
    /// 正文。
    pub foreground: u32,
    /// 辅助文字。
    pub muted: u32,
    /// 边框。
    pub border: u32,
    /// 弱边框。
    pub border_soft: u32,
    /// 侧栏。
    pub sidebar: u32,
    /// 侧栏正文。
    pub sidebar_foreground: u32,
    /// 侧栏辅助文字。
    pub sidebar_muted: u32,
    /// 侧栏活动背景。
    pub sidebar_selected: u32,
    /// 主操作。
    pub primary: u32,
    /// 主操作文字。
    pub primary_foreground: u32,
    /// 次级底面。
    pub secondary: u32,
    /// 强调背景。
    pub accent: u32,
    /// 强调文字。
    pub accent_foreground: u32,
    /// 选中背景。
    pub selected: u32,
    /// 焦点环。
    pub ring: u32,
    /// 危险。
    pub danger: u32,
    /// 警告。
    pub warning: u32,
    /// 未读。
    pub unread: u32,
    /// 成功。
    pub success: u32,
    /// 信息。
    pub info: u32,
    /// 强文字。
    pub text_strong: u32,
    /// 微弱悬停色。
    pub hover_subtle: AlphaColor,
    /// 文本选区底色。
    pub selection_bg: AlphaColor,
}

impl MailboxTheme {
    /// 根据窗口外观解析系统模式。
    #[must_use]
    pub fn for_window(
        palette: ThemePalette,
        mode: ThemeMode,
        density: ListDensity,
        appearance: WindowAppearance,
    ) -> Self {
        Self::resolve(
            palette,
            mode,
            density,
            matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        )
    }

    /// 解析四态色板。
    #[must_use]
    pub fn resolve(
        palette: ThemePalette,
        mode: ThemeMode,
        density: ListDensity,
        system_dark: bool,
    ) -> Self {
        let dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => system_dark,
        };
        let index = usize::from(palette == ThemePalette::Anthropic) * 2 + usize::from(dark);
        let [
            background,
            surface,
            surface_raised,
            foreground,
            muted,
            border,
            border_soft,
            sidebar,
            sidebar_foreground,
            sidebar_muted,
            sidebar_selected,
            primary,
            primary_foreground,
            secondary,
            accent,
            accent_foreground,
            selected,
            ring,
            danger,
            warning,
            unread,
            success,
            info,
            text_strong,
        ] = PALETTES[index];
        let (selection, opacity) = match (palette, dark) {
            (ThemePalette::Anthropic, true) => (accent, 0.42),
            (_, true) => (primary, 0.24),
            (_, false) => (primary, 0.16),
        };
        Self {
            dark,
            density,
            background,
            surface,
            surface_raised,
            foreground,
            muted,
            border,
            border_soft,
            sidebar,
            sidebar_foreground,
            sidebar_muted,
            sidebar_selected,
            primary,
            primary_foreground,
            secondary,
            accent,
            accent_foreground,
            selected,
            ring,
            danger,
            warning,
            unread,
            success,
            info,
            text_strong,
            hover_subtle: AlphaColor {
                rgb: foreground,
                opacity: if dark { 0.07 } else { 0.05 },
            },
            selection_bg: AlphaColor {
                rgb: selection,
                opacity,
            },
        }
    }

    /// CSS 六档色条及合成到底面的背景。
    #[must_use]
    pub fn importance(self, score: usize) -> Option<(u32, u32)> {
        let bars = [
            mix(self.muted, self.surface, 66),
            mix(self.muted, self.surface, 76),
            mix(self.muted, self.surface, 90),
            self.info,
            self.warning,
            self.danger,
        ];
        let bar = *bars.get(score)?;
        Some((bar, mix(bar, self.surface, [3, 4, 5, 5, 7, 9][score])))
    }

    /// 应在 Kit 初始化后调用。同步组件和 Base 语义 token。
    pub fn apply_to_components(self, cx: &mut App) {
        let mode = if self.dark {
            ComponentMode::Dark
        } else {
            ComponentMode::Light
        };
        if Theme::global(cx).mode != mode {
            Theme::change(mode, None, cx);
        }
        Theme::update(cx, |theme| {
            theme.colors = self.component_colors();
            theme.radius = px(RADII[1]);
            theme.radius_lg = px(RADII[2]);
            theme.font_size = px(FONT_SIZES[3]);
            theme.font_family = "Segoe UI".into();
        });
    }

    /// 生成覆盖原生组件的语义色板。
    #[must_use]
    pub fn component_colors(self) -> ThemeColor {
        let mut c = if self.dark {
            *ThemeColor::dark()
        } else {
            *ThemeColor::light()
        };
        macro_rules! paint {
            ($token:ident => $($field:ident),+ $(,)?) => { $(c.$field = rgb(self.$token).into();)+ };
        }
        paint!(background => background, title_bar, status_bar);
        paint!(surface => button_secondary, group_box, list, table);
        paint!(surface_raised => popover, list_head, table_head, table_foot);
        paint!(foreground => foreground, button_foreground, button_secondary_foreground, secondary_foreground, group_box_foreground, popover_foreground, list_highlight_foreground, table_head_foreground, table_foot_foreground, tab_foreground);
        paint!(muted => muted_foreground, description_list_label_foreground, caret);
        paint!(border => border, input, sidebar_border, list_active_border, table_active_border, title_bar_border, status_bar_border, window_border);
        paint!(border_soft => muted, table_row_border, skeleton);
        paint!(sidebar => sidebar);
        paint!(sidebar_foreground => sidebar_foreground, sidebar_accent_foreground);
        paint!(sidebar_selected => sidebar_accent);
        paint!(primary => primary, button_primary, sidebar_primary, progress_bar, slider_thumb);
        paint!(primary_foreground => primary_foreground, button_primary_foreground, sidebar_primary_foreground);
        paint!(secondary => secondary, button, tab, tab_bar, tab_bar_segmented, slider_bar, description_list_label, list_even, table_even, accordion);
        paint!(accent => accent, secondary_hover, button_hover, button_secondary_hover);
        paint!(accent_foreground => accent_foreground);
        paint!(selected => drop_target, list_active, table_active, tab_active, secondary_active, button_active, button_secondary_active);
        paint!(ring => ring, drag_border);
        paint!(danger => danger, danger_active, danger_hover, button_danger, button_danger_active, button_danger_hover);
        paint!(warning => warning, warning_active, warning_hover, button_warning, button_warning_active, button_warning_hover);
        paint!(unread => link, link_hover, link_active);
        paint!(success => success, success_active, success_hover, button_success, button_success_active, button_success_hover);
        paint!(info => info, info_active, info_hover, button_info, button_info_active, button_info_hover);
        paint!(surface => danger_foreground, button_danger_foreground, warning_foreground,
            button_warning_foreground, success_foreground, button_success_foreground, info_foreground, button_info_foreground);
        paint!(foreground => tab_active_foreground);
        c.selection = self.selection_bg.hsla();
        c.list_hover = self.hover_subtle.hsla();
        c.table_hover = c.list_hover;
        c.switch = rgb(if self.dark {
            self.secondary
        } else {
            mix(self.foreground, self.surface, 16)
        })
        .into();
        c.switch_thumb = rgb(if self.dark {
            mix(self.foreground, self.surface, 80)
        } else {
            self.surface_raised
        })
        .into();
        c.scrollbar = Hsla::transparent_black();
        c.scrollbar_thumb = AlphaColor {
            rgb: self.muted,
            opacity: if self.dark { 0.32 } else { 0.28 },
        }
        .hsla();
        c.scrollbar_thumb_hover = AlphaColor {
            rgb: self.muted,
            opacity: if self.dark { 0.52 } else { 0.48 },
        }
        .hsla();
        let primary_hover = rgb(mix(self.primary, self.surface, 87)).into();
        let primary_active = rgb(mix(self.primary, self.surface, 78)).into();
        c.primary_hover = primary_hover;
        c.button_primary_hover = primary_hover;
        c.primary_active = primary_active;
        c.button_primary_active = primary_active;
        c
    }
}

fn mix(from: u32, to: u32, weight: u32) -> u32 {
    [0, 8, 16]
        .into_iter()
        .map(|shift| {
            let a = (from >> shift) & 255;
            let b = (to >> shift) & 255;
            ((a * weight + b * (100 - weight) + 50) / 100) << shift
        })
        .sum()
}

/// 计算两个 RGB 色值的 WCAG 对比度。
#[must_use]
pub fn contrast(a: u32, b: u32) -> f64 {
    fn luminance(color: u32) -> f64 {
        [16, 8, 0]
            .into_iter()
            .zip([0.2126, 0.7152, 0.0722])
            .map(|(shift, weight)| {
                let c = f64::from((color >> shift) & 255) / 255.;
                weight
                    * if c <= 0.04045 {
                        c / 12.92
                    } else {
                        ((c + 0.055) / 1.055).powf(2.4)
                    }
            })
            .sum()
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_primary_buttons_use_color_with_readable_text() {
        for palette in [ThemePalette::SandGraphite, ThemePalette::Anthropic] {
            let theme =
                MailboxTheme::resolve(palette, ThemeMode::Dark, ListDensity::default(), true);
            let red = (theme.primary >> 16) & 255;
            let green = (theme.primary >> 8) & 255;
            let blue = theme.primary & 255;
            assert!(red != green || green != blue, "{palette:?} uses gray");
            for fill in [
                theme.primary,
                mix(theme.primary, theme.surface, 87),
                mix(theme.primary, theme.surface, 78),
                mix(theme.primary, theme.sidebar, 86),
            ] {
                assert!(
                    contrast(fill, theme.primary_foreground) >= 4.5,
                    "{palette:?}: {fill:06x}"
                );
            }
        }
    }
}
