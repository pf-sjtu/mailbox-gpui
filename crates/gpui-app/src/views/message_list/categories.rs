//! 按文字实际宽度排布收件箱分类及溢出项。
use super::Shell;
use crate::{
    theme::{FONT_SIZES, SPACING},
    views::{
        icons::{IconName, icon},
        ui::{
            self,
            context_menu::{Menu, MenuItem, dropdown},
        },
    },
};
use gpui_kit::{
    Context, Div, FontWeight, ParentElement, Styled, TextRun, Window, div, font, px, rgb,
};

impl Shell {
    pub(super) fn category_filters(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let i18n = self.i18n;
        let t = self.theme;
        let categories = [
            (None, "native.ui.allCategories", "native.ui.allCategories"),
            (Some("priority"), "mail.tab.priority", "mail.tab.priority"),
            (Some("action"), "mail.tab.action", "mail.tab.action"),
            (
                Some("transactional"),
                "native.ui.alertsShort",
                "mail.tab.transactional",
            ),
            (
                Some("newsletter"),
                "mail.tab.newsletter",
                "mail.tab.newsletter",
            ),
            (Some("screener"), "mail.tab.screener", "mail.tab.screener"),
        ];
        let gap = ui::ICON_GROUP_GAP;
        let widths = categories.map(|(_, key, _)| {
            label_width(window, i18n.text(key), t.foreground, FONT_SIZES[1]).ceil()
                + 2. * SPACING[1]
                + 2.
        });
        let more = i18n.text("native.ui.moreCategories");
        let more_width = label_width(window, more, t.foreground, FONT_SIZES[1]).ceil() + 24.;
        let current = categories
            .iter()
            .position(|(id, _, _)| *id == self.query.category)
            .unwrap_or(0);
        let show = visible_categories(width, widths, more_width, current);
        let select = |category, this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let mut query = this.query.clone();
            query.category = category;
            this.set_query(query, window, cx);
        };
        let shell = cx.weak_entity();
        div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(gap))
            .children(
                categories
                    .into_iter()
                    .enumerate()
                    .filter(|(index, _)| show[*index])
                    .map(|(index, (category, key, full))| {
                        Self::on_control(
                            ui::chip_titled(
                                ("category", index),
                                i18n.text(key),
                                i18n.text(full),
                                index == current,
                                t,
                            )
                            .flex_shrink_0(),
                            move |this, window, cx| select(category, this, window, cx),
                            cx,
                        )
                    }),
            )
            .children(show.contains(&false).then(|| {
                let items = categories
                    .into_iter()
                    .enumerate()
                    .filter(|(index, _)| !show[*index])
                    .map(|(index, (category, _, key))| {
                        MenuItem::new(i18n.text(key), move |this, w, cx| {
                            select(category, this, w, cx);
                        })
                        .checked(index == current)
                    })
                    .collect();
                let button = dropdown(
                    "category-more-anchor",
                    ui::secondary("category-more", more, t)
                        .h(px(24.))
                        .gap(px(gap))
                        .child(icon(IconName::ChevronDown, 12., t.muted)),
                    Menu {
                        title: more.into(),
                        items,
                    },
                    shell,
                );
                #[cfg(feature = "ui-harness")]
                let button = crate::harness::control_target("category-more", button);
                button
            }))
    }
}

pub(in crate::views) fn label_width(window: &Window, label: &str, ink: u32, size: f32) -> f32 {
    let mut face = font("Segoe UI");
    face.weight = FontWeight::MEDIUM;
    let run = TextRun {
        len: label.len(),
        font: face,
        color: rgb(ink).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(label.to_owned().into(), px(size), &[run], None)
            .width,
    )
}

fn visible_categories(width: f32, widths: [f32; 6], more_width: f32, current: usize) -> [bool; 6] {
    let gap = ui::ICON_GROUP_GAP;
    let mut show = [true; 6];
    if widths.iter().sum::<f32>() + gap * 5. > width {
        show = [false; 6];
        show[current] = true;
        let mut remaining = width - more_width - widths[current] - gap;
        for (index, chip_width) in widths.into_iter().enumerate() {
            if index != current && remaining >= chip_width + gap {
                show[index] = true;
                remaining -= chip_width + gap;
            }
        }
    }
    show
}

#[cfg(test)]
mod tests {
    use super::{ui, visible_categories};

    #[test]
    fn category_overflow_reserves_menu_space_and_keeps_current_category_visible() {
        let widths = [38., 120., 26., 44., 44., 44.];
        let gap = ui::ICON_GROUP_GAP;
        let more = 32.;
        let full = widths.iter().sum::<f32>() + 5. * gap;
        assert_eq!(visible_categories(full, widths, more, 5), [true; 6]);
        assert_eq!(
            visible_categories(more + widths[5] + widths[2] + 2. * gap, widths, more, 5),
            [false, false, true, false, false, true]
        );
        assert_eq!(
            visible_categories(
                more + widths[5] + widths[2] + 2. * gap - 1.,
                widths,
                more,
                5
            ),
            [false, false, false, false, false, true]
        );
        assert_eq!(
            visible_categories(0., widths, more, 1),
            [false, true, false, false, false, false]
        );
    }
}
