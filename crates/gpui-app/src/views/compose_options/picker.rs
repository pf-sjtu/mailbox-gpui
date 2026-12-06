//! 撰写时可切换的发件账户、身份、签名和模板。
use super::Shell;
use crate::{
    theme::SPACING,
    views::{
        icons::{IconName, icon},
        ui::{
            self,
            context_menu::{Menu, MenuItem, dropdown},
        },
    },
};
use gpui_kit::{
    Context, Div, ParentElement, StatefulInteractiveElement as _, Styled, Window, div, px, rgb,
};

impl Shell {
    pub(super) fn compose_picker(
        &self,
        (id, label): (&'static str, &'static str),
        options: Vec<(String, String)>,
        current: Option<&str>,
        disabled: bool,
        action: fn(&mut Self, String, &mut Window, &mut Context<Self>),
        cx: &Context<Self>,
    ) -> Div {
        let caption = options
            .iter()
            .find(|(id, _)| Some(id.as_str()) == current)
            .map_or_else(
                || self.i18n.text("native.ui.selectOption").to_owned(),
                |(_, name)| name.clone(),
            );
        let caption_element = || {
            div()
                .min_w_0()
                .truncate()
                .text_color(rgb(self.theme.foreground))
                .child(caption.clone())
        };
        let row = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(SPACING[2]))
            .child(div().w(px(62.)).flex_shrink_0().truncate().child(label));
        if id == "compose-account" && self.composer.draft.is_some() {
            return row.child(caption_element());
        }
        let session = self.composer.session;
        let items: Vec<_> = options
            .into_iter()
            .map(|(option, name)| {
                let checked = current == Some(option.as_str());
                MenuItem::new(label, move |this, w, cx| {
                    if this.composer.session == session
                        && !this.locked
                        && !this.composer.saving
                        && !this.composer.sending
                    {
                        action(this, option.clone(), w, cx);
                    }
                })
                .captioned(name)
                .checked(checked)
            })
            .collect();
        let disabled = disabled || items.is_empty();
        let picker = dropdown(
            format!("{id}-anchor"),
            ui::tooltip(
                ui::secondary(id, caption.clone(), self.theme),
                caption.clone(),
            )
            .min_w_0()
            .max_w(px(300.))
            .aria_label(format!("{label} · {caption}"))
            .child(icon(IconName::ChevronDown, 14., self.theme.muted)),
            Menu {
                title: label.into(),
                items,
            },
            cx.weak_entity(),
        )
        .disabled(disabled);
        #[cfg(feature = "ui-harness")]
        let picker = crate::harness::control_target(id, picker);
        row.child(picker)
    }
}
