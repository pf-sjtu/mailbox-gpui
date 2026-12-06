//! B1 采集夹具与真实布局、键盘断言。所有事件仅派发给隔离窗口。

use super::{
    Scenario, View,
    window::{press_key, target},
};
use crate::views::{SettingsTab, Shell, WorkspaceRoute};
use gpui_kit::{App, Entity, Focusable as _, Window, px};

pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    let (names, view) = match id.trim_end_matches("-dark") {
        "b1-quota" => (
            ["b1-quota", "b1-quota-dark"],
            View::Workspace(WorkspaceRoute::Settings(SettingsTab::Security)),
        ),
        "b1-directory" => (
            ["b1-directory", "b1-directory-dark"],
            View::Workspace(WorkspaceRoute::Settings(SettingsTab::Agents)),
        ),
        "b1-exclusions" => (
            ["b1-exclusions", "b1-exclusions-dark"],
            View::Workspace(WorkspaceRoute::Settings(SettingsTab::Unsubscribe)),
        ),
        "b1-compose" => (["b1-compose", "b1-compose-dark"], View::ComposeEmpty),
        "b1-link" => (["b1-link", "b1-link-dark"], View::List),
        "b1-error" => (["b1-error", "b1-error-dark"], View::List),
        "b1-toast" => (["b1-toast", "b1-toast-dark"], View::List),
        _ => return None,
    };
    Some((names[usize::from(id.ends_with("-dark"))], view))
}

pub(super) fn verify(
    scenario: Scenario,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), &'static str> {
    match scenario.id.trim_end_matches("-dark") {
        "b1-quota" => field_row("storage-limit", "cache-save-button", shell, window, cx)?,
        "b1-directory" => field_row("agents-directory", "agent-directory-add", shell, window, cx)?,
        "b1-exclusions" => field_row(
            "unsub-keywords",
            "unsub-keyword-save-btn",
            shell,
            window,
            cx,
        )?,
        "b1-compose" => {
            aligned("compose-to-label", "compose-to-input")?;
            if scenario.height < 540 {
                aligned("compose-to-input", "compose-copy-fields")?;
            }
            let measured = ["compose-to-label", "compose-to-input", "compose-subject"];
            let before = measured.map(target);
            shell.update(cx, |shell, cx| {
                shell.harness_b1_recipient("recipient@example.invalid", window, cx);
            });
            let _ = window.draw(cx);
            if before != measured.map(target) {
                return Err("收件人提示显隐时字段发生位移");
            }
            println!("UI_B1_CHECK compose_recipient_hint_keeps_fields_stable=true");
            shell.update(cx, |shell, cx| shell.harness_b1_recipient("", window, cx));
        }
        "b1-link" => {
            let trigger = shell.read(cx).search.focus_handle(cx);
            trigger.focus(window, cx);
            shell.update(cx, |shell, cx| shell.harness_b1_link(window, cx));
            let _ = window.draw(cx);
            if !shell.read(cx).harness_b1_cancel_focused(window) {
                return Err("确认框未默认聚焦取消");
            }
            if scenario.width == 480 {
                press_key("shift-tab", window, cx);
                if !shell.read(cx).harness_b1_details_focused(window) {
                    return Err("确认框滚动详情不在 Tab 顺序中");
                }
                let _ = window.draw(cx);
                press_key("end", window, cx);
                if !shell.read(cx).harness_detail_at_bottom() {
                    return Err("End 未将确认详情滚动到底部");
                }
                println!("UI_B1_CHECK details_tab_stop=true details_end_scroll=true");
            }
            press_key("escape", window, cx);
            if !shell.read(cx).harness_b1_dialog_closed() || !trigger.is_focused(window) {
                return Err("Esc 未关闭确认框并恢复触发焦点");
            }
            println!("UI_B1_CHECK cancel_default=true escape_restored=true");
            shell.update(cx, |shell, cx| shell.harness_b1_link(window, cx));
        }
        "b1-error" => {
            shell.update(cx, |shell, cx| {
                shell.state.messages.clear();
                cx.notify();
            });
            let _ = window.draw(cx);
            if super::window::take_target("b1-list-empty").is_none() {
                return Err("无错误时未显示空状态");
            }
            shell.update(cx, |shell, cx| {
                shell.list_error = Some("Fixture: connection timed out".into());
                cx.notify();
            });
            let _ = window.draw(cx);
            if target("b1-list-failed").is_none() || target("b1-list-empty").is_some() {
                return Err("失败视图缺失，或与空状态同屏");
            }
            println!("UI_B1_CHECK error_excludes_empty=true");
        }
        "b1-toast" => shell.update(cx, |shell, cx| shell.harness_b1_toast(window, cx)),
        _ => return Err("未知 B1 验收场景"),
    }
    Ok(())
}

fn field_row(
    field: &'static str,
    action: &'static str,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), &'static str> {
    let center = target(field).ok_or("缺少设置字段位置")?.y;
    shell.read(cx).harness_b1_reveal_field(center, window, cx);
    let _ = window.draw(cx);
    aligned(field, action)
}

fn aligned(field: &str, action: &str) -> Result<(), &'static str> {
    let y = f32::from(target(field).ok_or("缺少字段位置")?.y);
    let button_y = f32::from(target(action).ok_or("缺少同行控件位置")?.y);
    let delta = (y - button_y).abs();
    println!("UI_B1_CHECK {field} {action} center_delta={delta}");
    if delta <= f32::from(px(1.)) {
        Ok(())
    } else {
        Err("同行控件中心线偏差超过 1 逻辑像素")
    }
}
