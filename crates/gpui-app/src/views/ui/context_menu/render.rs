//! 呈现菜单、方向键位置与无障碍状态。
use super::{MenuItem, Placement, menu_origin, next_item};
use crate::{
    theme::{FONT_SIZES, SPACING},
    views::{
        icons::{IconName, icon},
        shell::Shell,
        ui,
    },
};
use gpui_kit::Role;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, anchored, canvas, deferred, div, point,
    prelude::FluentBuilder as _, px, rgb, size,
};

fn item_height(item: &MenuItem) -> f32 {
    let height = if item.unavailable.is_some() { 47. } else { 28. };
    height + if item.section { 5. } else { 0. }
}

// 首帧的视口两端都落在行边界上，并完整容纳首个可用项。
fn initial_list_layout(heights: &[f32], current: usize, available: f32) -> (f32, f32) {
    let top_padding = SPACING[1];
    let selected_bottom = top_padding + heights[..=current].iter().sum::<f32>();
    if available < heights[current] {
        return (available, 0.);
    }
    let mut first = 0;
    let mut row_top = 0.;
    if selected_bottom > available {
        row_top = top_padding;
        while selected_bottom - row_top > available {
            row_top += heights[first];
            first += 1;
        }
    }
    let mut end = if row_top == 0. { top_padding } else { 0. };
    for height in &heights[first..] {
        if end + height > available {
            return (end, row_top);
        }
        end += height;
    }
    let padded = end + SPACING[1] + SPACING[0];
    (if padded <= available { padded } else { end }, row_top)
}

impl Shell {
    #[allow(clippy::too_many_lines, reason = "菜单布局和无障碍交互按显示顺序声明")]
    pub(in crate::views) fn context_menu_view(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.context_menu.as_ref().filter(|_| {
            !self.locked
                && self.overlay.as_ref().is_none_or(|overlay| {
                    matches!(overlay, crate::views::overlays::Overlay::Label(_))
                })
        })?;
        let title = open.menu.title.clone();
        let theme = self.theme;
        let viewport = window.viewport_size();
        let width = px(if matches!(open.placement, Placement::Row(_)) {
            328.
        } else if matches!(open.placement, Placement::Dropdown(_)) {
            260.
        } else if open.menu.items.len() <= 3 {
            222.
        } else {
            286.
        })
        .min(viewport.width - px(12.));
        let padding = 2. * SPACING[1] + 2.;
        let heading_height = if title.is_empty() { 0. } else { 38. };
        let heights: Vec<_> = open.menu.items.iter().map(item_height).collect();
        let desired_height = padding + heading_height + heights.iter().sum::<f32>();
        let height = px(desired_height).min(viewport.height - px(12.));
        let mut max_height = viewport.height - px(12.);
        let position = match open.placement {
            Placement::Row(row) => {
                let origin = menu_origin(row, size(width, height), viewport);
                if origin.y >= row.bottom() {
                    max_height = viewport.height - origin.y - px(6.);
                } else if origin.y < row.top()
                    && origin.x < row.right()
                    && origin.x + width > row.left()
                {
                    max_height = row.top() - px(6.) - origin.y;
                }
                origin
            }
            Placement::Dropdown(button) => {
                let inset = px(6.);
                let below = viewport.height - button.bottom() - 2. * inset;
                let above = button.top() - 2. * inset;
                let x = (button.right() - width).clamp(inset, viewport.width - width - inset);
                if below >= height || below >= above {
                    max_height = below;
                    point(x, button.bottom() + inset)
                } else {
                    max_height = above;
                    point(x, button.top() - inset - height.min(above))
                }
            }
            Placement::Point(position) => point(
                position.x.clamp(px(6.), viewport.width - px(6.)),
                position.y.clamp(px(6.), viewport.height - px(6.)),
            ),
        };
        let scroll = open.scroll.clone();
        let (list_height, offset) = initial_list_layout(
            &heights,
            open.initial,
            (max_height - px(heading_height + 2.)).max(px(0.)).as_f32(),
        );
        if !open.initial_positioned.replace(true) {
            scroll.set_offset(point(px(0.), px(-offset)));
        }
        let scroll_bar = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let available = bounds.size.height - px(12.);
                let overflow = scroll.max_offset().y;
                // ScrollHandle 包含内边距的少量差值。项目完整可见时无需提示。
                if overflow <= px(2. * SPACING[1] + 2.) || available <= px(0.) {
                    return;
                }
                let thumb = (available * (available / (available + overflow)))
                    .max(px(16.))
                    .min(available);
                let top = bounds.top()
                    + px(6.)
                    + (available - thumb) * (-scroll.offset().y / overflow).clamp(0., 1.);
                window.paint_quad(gpui_kit::fill(
                    gpui_kit::Bounds::new(point(bounds.right() - px(5.), top), size(px(3.), thumb)),
                    rgb(theme.muted),
                ));
            },
        )
        .absolute()
        .inset_0();
        let panel = div()
            .id("mailbox-context-menu")
            .role(Role::Menu)
            .aria_label(title.clone())
            .occlude()
            .track_focus(&open.focus)
            .w(width)
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.surface_raised))
            .shadow_md()
            .on_mouse_down_out(
                cx.listener(|this, _, window, cx| this.close_context_menu(window, cx)),
            )
            .on_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    let Some(menu) = this.context_menu.as_mut() else {
                        return;
                    };
                    match event.keystroke.key.as_str() {
                        "escape" => this.close_context_menu(window, cx),
                        "enter" => {
                            let index = menu.current;
                            this.invoke_context_item(index, window, cx);
                        }
                        "up" | "down" => {
                            menu.current = next_item(
                                menu.menu.items.len(),
                                menu.current,
                                event.keystroke.key == "up",
                            );
                            menu.scroll.scroll_to_item(menu.current);
                            if menu.current + 1 == menu.menu.items.len() {
                                menu.scroll
                                    .set_offset(point(px(0.), -menu.scroll.max_offset().y));
                            }
                            cx.notify();
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
            .when(!title.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex_shrink_0()
                        .px(px(SPACING[2]))
                        .py(px(SPACING[1]))
                        .h(px(38.))
                        .line_height(px(15.))
                        .line_clamp(2)
                        .text_size(px(FONT_SIZES[1]))
                        .text_color(rgb(theme.muted))
                        .child(title),
                )
            });
        let show_icons = open
            .menu
            .items
            .iter()
            .any(|item| item.icon.is_some() || item.checked.is_some());
        let list = div()
            .id("context-menu-items")
            .max_h(px(list_height))
            .overflow_y_scroll()
            .track_scroll(&open.scroll)
            .p(px(SPACING[1]))
            .children(open.menu.items.iter().enumerate().map(|(index, item)| {
                let enabled = item.unavailable.is_none();
                let label = item.caption.clone().unwrap_or_else(|| item.label.into());
                let accessible_label = item.unavailable.map_or_else(
                    || label.clone(),
                    |reason| format!("{label} · {reason}").into(),
                );
                let weak = cx.weak_entity();
                let color = if !enabled {
                    theme.muted
                } else if item.danger {
                    theme.danger
                } else {
                    theme.foreground
                };
                let row = ui::tooltip(
                    div()
                        .id(("context-item", index))
                        .role(if item.checked.is_some() {
                            Role::MenuItemRadio
                        } else {
                            Role::MenuItem
                        })
                        .when_some(item.checked, |row, checked| {
                            row.aria_toggled(checked.into())
                        })
                        .h(px(if enabled { 28. } else { 47. }))
                        .px(px(SPACING[2]))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .text_size(px(FONT_SIZES[2]))
                        .gap(px(SPACING[2]))
                        .text_color(rgb(color))
                        .when(cfg!(feature = "ui-harness"), |row| {
                            row.relative().child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, (), _, _| {
                                        #[cfg(feature = "ui-harness")]
                                        crate::harness::record_polish_target(
                                            format!("context-item-{index}"),
                                            bounds,
                                        );
                                        #[cfg(not(feature = "ui-harness"))]
                                        let _ = bounds;
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                        .when(index == open.current, |row| {
                            row.bg(rgb(theme.selected)).aria_active_descendant()
                        })
                        .when(show_icons, |row| {
                            row.child(
                                div().size(px(15.)).flex_shrink_0().children(
                                    item.icon
                                        .or_else(|| {
                                            item.checked
                                                .filter(|&checked| checked)
                                                .map(|_| IconName::Check)
                                        })
                                        .map(|name| icon(name, 15., color)),
                                ),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(label.clone())
                                .when_some(item.unavailable, |label, reason| {
                                    label.child(div().text_size(px(FONT_SIZES[0])).child(reason))
                                }),
                        )
                        .when_some(item.scope, |row, scope| {
                            let label = self.mail_scope_label(scope);
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(FONT_SIZES[0]))
                                    .text_color(rgb(theme.muted))
                                    .child(label),
                            )
                        })
                        .when(enabled, |row| {
                            row.hover(move |row| row.bg(rgb(theme.accent)))
                                .when_some(item.shortcut.clone(), |row, shortcut| {
                                    row.aria_keyshortcuts(shortcut.clone()).child(
                                        div()
                                            .text_size(px(FONT_SIZES[0]))
                                            .text_color(rgb(theme.muted))
                                            .child(shortcut),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.invoke_context_item(index, window, cx);
                                }))
                                .on_a11y_action(
                                    gpui_kit::AccessibleAction::Click,
                                    move |_, window, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.invoke_context_item(index, window, cx);
                                        });
                                    },
                                )
                        }),
                    item.unavailable.map_or(label, Into::into),
                )
                .aria_label(accessible_label)
                .when(!enabled, |row| {
                    row.cursor_not_allowed()
                        .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                });
                div()
                    .when(item.section, |group| {
                        group.child(div().my(px(2.)).h(px(1.)).bg(rgb(theme.border)))
                    })
                    .child(row)
            }))
            .child(div().h(px(SPACING[0])));
        let viewport = div().relative().child(list).child(scroll_bar);
        #[cfg(feature = "ui-harness")]
        let viewport = viewport.child(crate::harness::measure_polish_target("context-menu"));
        Some(
            deferred(anchored().position(position).child(panel.child(viewport)))
                .with_priority(gpui_kit::base::POPUP_PRIORITY)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{SPACING, initial_list_layout};

    #[test]
    fn initial_scroll_aligns_to_a_complete_row_even_at_the_bottom() {
        let heights = [47., 47., 52., 28., 28.];
        let (fitted, offset) = initial_list_layout(&heights, 4, 180.);
        let expected = SPACING[1] + heights[0];
        assert!((offset - expected).abs() < f32::EPSILON);
        assert!(fitted < 180.);
        assert!(SPACING[1] + heights.iter().sum::<f32>() - offset <= fitted);
    }

    #[test]
    fn initial_scroll_leaves_all_rows_in_place_when_the_selection_fits() {
        let (fitted, offset) = initial_list_layout(&[47., 28., 28.], 1, 98.);
        assert!((fitted - (SPACING[1] + 47. + 28.)).abs() < f32::EPSILON);
        assert!(offset.abs() < f32::EPSILON);
    }
}
