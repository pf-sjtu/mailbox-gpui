//! 搜索框和撰写框的选择及快捷键路由验收。
use super::{click, press_key, target};
use crate::views::Shell;
use gpui_kit::{
    App, AsKeystroke as _, Entity, Focusable as _, MouseButton, Window,
    component::input::{Copy, InputState},
};

pub(super) fn advanced_scroll(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let overflow = shell.read(cx).harness_detail_has_overflow();
    let Some(input) = shell.read(cx).harness_advanced_focus_handle(false, cx) else {
        return false;
    };
    input.focus(window, cx);
    let _ = window.draw(cx);
    press_key("end", window, cx);
    let no_input_scroll = !overflow || !shell.read(cx).harness_detail_at_bottom();
    press_key("ctrl-a", window, cx);
    let input_priority = no_input_scroll && shell.read(cx).harness_advanced_input_selects_text(cx);
    let Some(scroll) = shell.read(cx).harness_advanced_focus_handle(true, cx) else {
        return false;
    };
    scroll.focus(window, cx);
    let _ = window.draw(cx);
    press_key("end", window, cx);
    let reaches_bottom = !overflow || shell.read(cx).harness_detail_at_bottom();
    press_key("home", window, cx);
    println!(
        "UI_B4_CHECK advanced_input_priority={input_priority} overflow={overflow} keyboard_scroll_reaches_bottom={reaches_bottom}"
    );
    input_priority && reaches_bottom
}

pub(super) fn input_shortcuts(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(body) = target("reader-text-1") else {
        return false;
    };
    click(body.center(), MouseButton::Left, window, cx);
    let _ = window.draw(cx);
    let body_focused = shell.read(cx).harness_reader_body_focused(window);
    println!("UI_B4_CHECK reader_body_focused={body_focused}");
    if !body_focused {
        return false;
    }
    press_key("ctrl-a", window, cx);
    shell.update(cx, |shell, _| shell.harness_clipboard_sentinel());
    let search = shell.read(cx).search.clone();
    let copy_before = !window
        .bindings_for_action_in(&Copy, &search.focus_handle(cx))
        .is_empty();
    println!("UI_B4_CHECK reader_search_copy_binding_before_navigation={copy_before}");
    // 窄屏阅读器卸载列表。通过产品快捷键打开列表并挂载搜索框。
    press_key("/", window, cx);
    let _ = window.draw(cx);
    let mounted_focus = search.focus_handle(cx).is_focused(window);
    println!("UI_B4_CHECK reader_search_mounted_focus={mounted_focus}");
    if !mounted_focus {
        return false;
    }
    input_selection(shell, &search, "fixture search", window, cx)
}

pub(super) fn compose_input_shortcuts(
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let subject = shell.read(cx).harness_compose_subject();
    shell.update(cx, |shell, _| shell.harness_clipboard_sentinel());
    input_selection(shell, &subject, "fixture subject", window, cx)
}

fn input_selection(
    shell: &Entity<Shell>,
    input: &Entity<InputState>,
    fixture: &str,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let focus = input.update(cx, |input, cx| {
        input.set_value(fixture, window, cx);
        let focus = input.focus_handle(cx);
        focus.focus(window, cx);
        focus
    });
    let _ = window.draw(cx);
    press_key("end", window, cx);
    if input.read(cx).selected_text().bytes().next().is_some() {
        return false;
    }
    // 未选中文字时输入框 Copy 不访问系统剪贴板。
    press_key("ctrl-c", window, cx);
    press_key("ctrl-a", window, cx);
    let copy_binding = window
        .bindings_for_action_in(&Copy, &focus)
        .iter()
        .any(|binding| {
            binding.keystrokes().first().is_some_and(|key| {
                let key = key.as_keystroke();
                key.key == "c" && key.modifiers.control
            })
        });
    let selects_input = input.read(cx).selected_text() == fixture;
    let reader_copy_blocked = window
        .bindings_for_action_in(&crate::actions::CopyReaderText, &focus)
        .is_empty();
    let clipboard_preserved =
        shell.read(cx).harness_reader_clipboard() == Some("clipboard sentinel");
    println!(
        "UI_B4_CHECK selects_input={selects_input} copy_binding={copy_binding} reader_copy_blocked={reader_copy_blocked} clipboard_preserved={clipboard_preserved}"
    );
    selects_input && copy_binding && reader_copy_blocked && clipboard_preserved
}
