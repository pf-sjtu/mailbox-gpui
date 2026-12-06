//! 供隔离原生夹具读取菜单状态。
use super::{Menu, Placement, Shell};
use gpui_kit::{Bounds, Pixels};

impl Shell {
    pub(in crate::views) fn harness_current_menu(&self) -> Option<&Menu> {
        self.context_menu.as_ref().map(|open| &open.menu)
    }

    pub(crate) fn harness_menu_signature(&self) -> Option<(String, Vec<(&'static str, bool)>)> {
        let open = self.context_menu.as_ref()?;
        Some((
            open.menu.title.clone(),
            open.menu
                .items
                .iter()
                .map(|item| (item.label, item.unavailable.is_none()))
                .collect(),
        ))
    }
    pub(crate) fn harness_menu_shortcuts(&self) -> Option<Vec<&str>> {
        self.context_menu
            .as_ref()?
            .menu
            .items
            .iter()
            .map(|item| item.shortcut.as_deref())
            .collect()
    }

    pub(crate) fn harness_menu_anchor(&self) -> Option<Bounds<Pixels>> {
        match self.context_menu.as_ref()?.placement {
            Placement::Row(bounds) | Placement::Dropdown(bounds) => Some(bounds),
            Placement::Point(_) => None,
        }
    }

    pub(crate) fn harness_menu_viewport(&self) -> Option<Bounds<Pixels>> {
        Some(self.context_menu.as_ref()?.scroll.bounds())
    }

    pub(crate) fn harness_menu_current(&self) -> Option<(&'static str, Option<&'static str>)> {
        let menu = self.context_menu.as_ref()?;
        let item = &menu.menu.items[menu.current];
        Some((item.label, item.unavailable))
    }
    pub(crate) fn harness_menu_position(&self) -> Option<(usize, usize)> {
        let menu = self.context_menu.as_ref()?;
        Some((menu.current, menu.menu.items.len()))
    }
}
