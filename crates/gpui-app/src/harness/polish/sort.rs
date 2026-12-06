use super::{press_key, target};
use crate::views::Shell;
use gpui_kit::{App, Entity, Window, px};

pub(super) fn verify_list_sort(
    id: &str,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    verify_sort_layout("mail-list-categories", window)
        && (id != "sort-menu" || exercise_menu(shell, window, cx))
}

pub(in crate::harness) fn verify_search_sort(
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let _ = window.draw(cx);
    verify_sort_layout("search-result-count", window)
        && shell.read(cx).harness_search_sort_offers_relevance()
}

fn verify_sort_layout(peer: &str, window: &Window) -> bool {
    let (Some(sort), Some(peer)) = (target("mail-list-sort"), target(peer)) else {
        eprintln!("UI_POLISH_SORT missing geometry for mail-list-sort or {peer}");
        return false;
    };
    let compact_window = window.viewport_size().width <= px(480.);
    let aligned = (sort.center().y - peer.center().y).abs() <= px(1.);
    let visible = peer.right() <= sort.left() && sort.right() <= window.viewport_size().width;
    // 锚点画布位于焦点边框内，边框按显示比例对齐到物理像素。
    let sized = (px(22.)..=px(24.)).contains(&sort.size.height)
        && if compact_window {
            (px(26.)..=px(28.)).contains(&sort.size.width)
        } else {
            sort.size.width > px(28.)
        };
    if !(aligned && visible && sized) {
        eprintln!("UI_POLISH_SORT layout sort={sort:?} peer={peer:?} compact={compact_window}");
    }
    aligned && visible && sized
}

fn exercise_menu(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    shell.update(cx, |this, cx| this.harness_focus_search_help(window, cx));
    for _ in 0..24 {
        if shell.read(cx).harness_sort_button_focused(window) {
            break;
        }
        press_key("tab", window, cx);
    }
    let reached = shell.read(cx).harness_sort_button_focused(window);
    press_key("enter", window, cx);
    let _ = window.draw(cx);
    let anchored = target("mail-list-sort")
        .is_some_and(|bounds| shell.read(cx).harness_menu_anchor() == Some(bounds));
    let start = shell.read(cx).harness_menu_current();
    press_key("down", window, cx);
    let moved = shell.read(cx).harness_menu_current() != start;
    press_key("escape", window, cx);
    let restored = shell.read(cx).harness_sort_button_focused(window);
    let _ = window.draw(cx);
    press_key("space", window, cx);
    let reopened = shell
        .read(cx)
        .harness_menu_signature()
        .is_some_and(|(_, items)| items.len() == 4);
    if !(reached && anchored && moved && restored && reopened) {
        eprintln!(
            "UI_POLISH_SORT tab={reached} anchor={anchored} arrow={moved} escape={restored} space={reopened}"
        );
    }
    reached && anchored && moved && restored && reopened
}
