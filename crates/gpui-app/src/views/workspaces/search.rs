//! 临时地址与联系人共用的原生列表搜索框。

use gpui_kit::{
    App, AppContext, Context, Div, Entity, Focusable, ParentElement, Styled, Window,
    component::input::{Input, InputEvent, InputState},
    div, px,
};

use super::{WorkspaceRoute, WorkspacesView, logic::personal_mode, widgets::row};

impl WorkspacesView {
    pub(super) fn ensure_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.locked || self.search.is_some() {
            return;
        }
        let query = match self.route {
            WorkspaceRoute::TempMail => self.temp.search_query(),
            WorkspaceRoute::Contacts => self.contacts.search_query(),
            _ => return,
        };
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(query.to_owned(), window, cx);
            input
        });
        cx.subscribe_in(&input, window, |this, _, event, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_search(w, cx);
            }
        })
        .detach();
        self.search = Some(input);
    }

    pub(super) fn clear_search_value(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = &self.search {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub(super) fn search_typing(&self, window: &Window, cx: &App) -> bool {
        self.dialog.is_none()
            && match self.route {
                WorkspaceRoute::Contacts => true,
                WorkspaceRoute::TempMail => personal_mode(self.temp.mode),
                _ => false,
            }
            && self
                .search
                .as_ref()
                .is_some_and(|field| field.focus_handle(cx).is_focused(window))
    }

    fn submit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() || self.dialog.is_some() {
            return;
        }
        let Some(input) = &self.search else {
            return;
        };
        let query = input.read(cx).value().trim().to_owned();
        match self.route {
            WorkspaceRoute::TempMail if personal_mode(self.temp.mode) => {
                self.search_temp(query, window, cx);
            }
            WorkspaceRoute::Contacts => self.search_contacts(query, window, cx),
            _ => {}
        }
    }

    pub(super) fn render_search(&self, label: &'static str, cx: &Context<Self>) -> Div {
        let enabled = self.idle()
            && (self.route != WorkspaceRoute::Contacts || !self.snapshot.accounts.is_empty());
        row()
            .children(self.search.as_ref().map(|input: &Entity<InputState>| {
                div()
                    .w(px(224.))
                    .max_w_full()
                    .child(Input::new(input).aria_label(label).disabled(!enabled))
            }))
            .child(self.button(
                "workspace-search",
                label,
                false,
                enabled,
                Self::submit_search,
                cx,
            ))
    }
}
