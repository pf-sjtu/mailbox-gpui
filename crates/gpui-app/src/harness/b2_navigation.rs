use super::{App, Entity, Shell, Window, WorkspaceRoute, press_key};

pub(super) fn verify_settings_directory(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    shell.update(cx, |shell, cx| shell.harness_b2_directory_focus(window, cx));
    let _ = window.draw(cx);
    press_key("end", window, cx);
    let _ = window.draw(cx);
    assert!(shell.read(cx).harness_b2_directory_item(true, window, cx));
    press_key("home", window, cx);
    let _ = window.draw(cx);
    assert!(shell.read(cx).harness_b2_directory_item(false, window, cx));
    println!("UI_B2_CHECK settings_directory_keyboard_scroll=true");
}

pub(super) fn tool_pin(
    stage: u8,
    width: u16,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    if stage != 0 {
        assert_eq!(
            shell.read(cx).harness_b2_pinned(),
            Some(WorkspaceRoute::Tasks)
        );
        println!("UI_B2_CHECK tool_keyboard=true pin_replaced=true");
        return (stage, true);
    }
    shell.update(cx, |shell, cx| shell.harness_b2_tool_focus(window, cx));
    let _ = window.draw(cx);
    if width == 480 {
        press_key("end", window, cx);
        let _ = window.draw(cx);
        assert!(shell.read(cx).harness_b2_tool_item(true, window));
        press_key("home", window, cx);
        let _ = window.draw(cx);
        assert!(shell.read(cx).harness_b2_tool_item(false, window));
        println!("UI_B2_CHECK tool_directory_keyboard_scroll=true");
    }
    press_key("down", window, cx);
    let _ = window.draw(cx);
    press_key("enter", window, cx);
    assert_eq!(shell.read(cx).route, WorkspaceRoute::Tasks);
    shell.update(cx, |shell, cx| {
        shell.navigate(WorkspaceRoute::Tools, window, cx);
        shell.toggle_pinned_tool(WorkspaceRoute::Contacts, window, cx);
        shell.toggle_pinned_tool(WorkspaceRoute::Tasks, window, cx);
    });
    (1, false)
}
