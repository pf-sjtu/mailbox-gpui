//! 从真实渲染的行边界和焦点检查列表键盘路径。
use super::{fixtures, window::press_key};
use crate::views::{Pane, Shell};
use gpui_kit::{
    AnyWindowHandle, App, AsyncApp, BackgroundExecutor, Bounds, Entity, FocusHandle, Pixels, Point,
    Styled, Window, canvas,
};
use std::{cell::RefCell, collections::HashMap, time::Duration};
use uuid::Uuid;

type RowTarget = (Bounds<Pixels>, FocusHandle);

thread_local! {
    static ROWS: RefCell<HashMap<String, RowTarget>> = RefCell::default();
}

pub(crate) fn row_target(id: &str, focus: &FocusHandle) -> impl gpui_kit::IntoElement + use<> {
    let (id, focus) = (id.to_owned(), focus.clone());
    canvas(
        |_, _, _| (),
        move |bounds, (), _, _| {
            ROWS.with_borrow_mut(|rows| rows.insert(id, (bounds, focus)));
        },
    )
    .absolute()
    .inset_0()
}

fn row(id: Uuid) -> Option<RowTarget> {
    ROWS.with_borrow(|rows| rows.get(&id.to_string()).cloned())
}

pub(super) fn position(id: Uuid) -> Option<Point<Pixels>> {
    row(id).map(|(bounds, _)| bounds.center())
}

pub(super) fn bounds(id: Uuid) -> Option<Bounds<Pixels>> {
    row(id).map(|(bounds, _)| bounds)
}

fn focused(id: Uuid, w: &Window) -> bool {
    row(id).is_some_and(|(_, focus)| focus.is_focused(w))
}

pub(super) fn focus_first(w: &mut Window, cx: &mut App) -> bool {
    for _ in 0..128 {
        if focused(fixtures::MARKETING, w) {
            return true;
        }
        press_key("tab", w, cx);
    }
    false
}

pub(super) async fn exercise(
    handle: AnyWindowHandle,
    shell: &Entity<Shell>,
    timer: &BackgroundExecutor,
    cx: &mut AsyncApp,
) -> bool {
    let tab_round_trip = cx.update(|cx| {
        handle
            .update(cx, |_, w, cx| {
                press_key("shift-tab", w, cx);
                let moved_back = !focused(fixtures::MARKETING, w);
                press_key("tab", w, cx);
                moved_back && focused(fixtures::MARKETING, w)
            })
            .unwrap_or(false)
    });
    if !tab_round_trip {
        eprintln!("UI_ROW_FOCUS: Shift+Tab and Tab did not return to the first row");
        return false;
    }
    for (key, start, next) in [
        ("down", fixtures::MARKETING, fixtures::PLAIN_MAIL),
        ("up", fixtures::PLAIN_MAIL, fixtures::MARKETING),
        ("space", fixtures::MARKETING, fixtures::MARKETING),
    ] {
        let moved = cx.update(|cx| {
            handle
                .update(cx, |_, w, cx| {
                    if !focused(start, w) {
                        eprintln!("UI_ROW_FOCUS {key}: expected initial row {start}");
                        return false;
                    }
                    press_key(key, w, cx);
                    let matched = focused(next, w);
                    if !matched {
                        eprintln!("UI_ROW_FOCUS {key}: did not move focus to {next}");
                    }
                    matched
                })
                .unwrap_or(false)
        });
        if !moved {
            return false;
        }
        timer.timer(Duration::from_millis(100)).await;
    }
    cx.update(|cx| {
        let shell = shell.read(cx);
        let checked = shell
            .state
            .checked
            .contains(&fixtures::MARKETING.to_string());
        let on_list = shell.layout.narrow == Pane::List;
        if !(checked && on_list) {
            eprintln!("UI_ROW_FOCUS space: checked={checked}, on_list={on_list}");
        }
        checked && on_list
    })
}

pub(super) async fn open(
    handle: AnyWindowHandle,
    shell: &Entity<Shell>,
    timer: &BackgroundExecutor,
    cx: &mut AsyncApp,
) -> bool {
    cx.update(|cx| {
        let _ = handle.update(cx, |_, w, cx| press_key("enter", w, cx));
    });
    for _ in 0..20 {
        timer.timer(Duration::from_millis(100)).await;
        if cx.update(|cx| {
            let shell = shell.read(cx);
            shell.layout.narrow == Pane::Reader && shell.harness_loaded_mail(fixtures::MARKETING)
        }) {
            return true;
        }
    }
    false
}
