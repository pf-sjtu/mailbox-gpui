//! B4 的窗口内键盘和菜单采集场景。
use super::{
    Scenario, View, polish,
    window::{enable_fixture_input, press_key},
};
use crate::actions::catalog::ActionId as Id;
use crate::views::{Pane, SettingsTab, Shell, WorkspaceRoute};
use gpui_kit::{App, Entity, Focusable, MouseButton, Window};
use mailbox_service::runtime::{SyncConnection, SyncCoverage, SyncFolderScope};

mod fixtures;
mod recovery;

pub(super) use fixtures::{seed, verify_legacy_menu};

pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    let (names, view) = match id.trim_end_matches("-dark") {
        "b4-palette" => (["b4-palette", "b4-palette-dark"], View::List),
        "b4-palette-enter" => (
            ["b4-palette-enter", "b4-palette-enter-dark"],
            View::Workspace(WorkspaceRoute::Settings(SettingsTab::Security)),
        ),
        "b4-palette-search" => (["b4-palette-search", "b4-palette-search-dark"], View::List),
        "b4-palette-empty-folder" => (
            ["b4-palette-empty-folder", "b4-palette-empty-folder-dark"],
            View::List,
        ),
        "b4-palette-disabled" => (
            ["b4-palette-disabled", "b4-palette-disabled-dark"],
            View::List,
        ),
        "b4-shortcuts" => (["b4-shortcuts", "b4-shortcuts-dark"], View::List),
        "b4-shortcuts-ai" => (
            ["b4-shortcuts-ai", "b4-shortcuts-ai-dark"],
            View::Workspace(WorkspaceRoute::AiCenter),
        ),
        "b4-cleanup-menu" => (
            ["b4-cleanup-menu", "b4-cleanup-menu-dark"],
            View::Workspace(WorkspaceRoute::AiCenter),
        ),
        "b4-reconnect" => (["b4-reconnect", "b4-reconnect-dark"], View::List),
        "b4-partial" => (["b4-partial", "b4-partial-dark"], View::List),
        "b4-partial-long" => (["b4-partial-long", "b4-partial-long-dark"], View::List),
        "b4-offline" => (["b4-offline", "b4-offline-dark"], View::List),
        "b4-account-menu" => (["b4-account-menu", "b4-account-menu-dark"], View::List),
        "b4-tool-menu" => (
            ["b4-tool-menu", "b4-tool-menu-dark"],
            View::Workspace(WorkspaceRoute::Tools),
        ),
        "b4-rule-menu" => (
            ["b4-rule-menu", "b4-rule-menu-dark"],
            View::Workspace(WorkspaceRoute::Rules),
        ),
        "b4-rule-confirm" => (
            ["b4-rule-confirm", "b4-rule-confirm-dark"],
            View::Workspace(WorkspaceRoute::Rules),
        ),
        "b4-contact-menu" => (
            ["b4-contact-menu", "b4-contact-menu-dark"],
            View::Workspace(WorkspaceRoute::Contacts),
        ),
        "b4-task-menu" => (
            ["b4-task-menu", "b4-task-menu-dark"],
            View::Workspace(WorkspaceRoute::Tasks),
        ),
        "b4-label-menu" => (["b4-label-menu", "b4-label-menu-dark"], View::List),
        "b4-temp-address-menu" => (
            ["b4-temp-address-menu", "b4-temp-address-menu-dark"],
            View::Workspace(WorkspaceRoute::TempMail),
        ),
        "b4-temp-delete-confirm" => (
            ["b4-temp-delete-confirm", "b4-temp-delete-confirm-dark"],
            View::Workspace(WorkspaceRoute::TempMail),
        ),
        "b4-temp-mail-menu" => (
            ["b4-temp-mail-menu", "b4-temp-mail-menu-dark"],
            View::Workspace(WorkspaceRoute::TempMail),
        ),
        _ => return None,
    };
    Some((names[usize::from(id.ends_with("-dark"))], view))
}

pub(super) fn capture_scenario(scenario: Scenario) -> Scenario {
    if scenario.id.trim_end_matches("-dark") == "b4-reconnect" {
        Scenario {
            view: View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
            ..scenario
        }
    } else {
        scenario
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "隔离验收按场景集中声明状态与按键步骤"
)]
pub(super) fn step(
    scenario: Scenario,
    stage: u8,
    shell: &Entity<Shell>,
    w: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    if let Some(result) = recovery::step(scenario, stage, shell, w, cx) {
        return result;
    }
    let id = scenario.id.trim_end_matches("-dark");
    if id == "b4-palette-enter" && stage > 0 {
        if stage == 1 {
            let _ = w.draw(cx);
            press_key("enter", w, cx);
            return (2, false);
        }
        let focused = shell.read(cx).harness_b2_quota_is_focused(w, cx);
        if focused {
            println!("UI_B4_CHECK palette_enter_focuses_setting=true");
        }
        return (stage, focused);
    }
    if stage == 0 {
        if matches!(
            id,
            "b4-temp-address-menu" | "b4-temp-mail-menu" | "b4-temp-delete-confirm"
        ) && !shell.update(cx, |shell, cx| {
            shell.harness_b4_temp_menu(id == "b4-temp-mail-menu", cx)
        }) {
            return (stage, false);
        }
        enable_fixture_input();
        println!("UI_B4_STAGE {} fixture initialized", scenario.id);
        shell.update(cx, |shell, cx| {
            if matches!(id, "b4-partial" | "b4-offline" | "b4-account-menu") {
                shell.layout.narrow = Pane::Sidebar;
            }
            if matches!(id, "b4-partial" | "b4-offline") {
                let account = shell.state.accounts[0].account_id.clone();
                let offline = id == "b4-offline";
                shell.state.sync_coverage.insert(
                    account.clone(),
                    SyncCoverage {
                        completed: vec![SyncFolderScope {
                            id: "inbox".into(),
                            name: "Inbox".into(),
                            error_code: None,
                        }],
                        retry: vec![SyncFolderScope {
                            id: "archive".into(),
                            name: "Archive/Research".into(),
                            error_code: Some("SYNC_TIMEOUT".into()),
                        }],
                        last_success_at_epoch_secs: Some(1_796_434_200),
                        connection: if offline {
                            SyncConnection::Offline
                        } else {
                            SyncConnection::Normal
                        },
                        cache_readable: true,
                    },
                );
                if !offline {
                    shell.open_sync_details(&account, cx);
                }
            }
            if id == "b4-label-menu" {
                shell.harness_b4_label_dialog(&super::fixtures::MARKETING.to_string(), w, cx);
            }
            if id == "b4-shortcuts-ai" {
                shell.harness_b4_focus_ai_cleanup(w, cx);
            }
            cx.notify();
        });
        if id == "b4-palette-enter" {
            let focus = shell.read(cx).focus.clone();
            focus.focus(w, cx);
            let _ = w.draw(cx);
            press_key("ctrl-k", w, cx);
            shell.update(cx, |shell, cx| {
                shell.harness_b4_palette_query("正文配额", w, cx);
            });
        }
        return (1, false);
    }
    let done = match id {
        "b4-shortcuts-ai" => {
            let _ = w.draw(cx);
            press_key("?", w, cx);
            assert!(shell.read(cx).harness_b4_help_is_ai_cleanup());
            println!("UI_B4_CHECK ai_cleanup_help_scope=true");
            true
        }
        "b4-palette" | "b4-palette-search" | "b4-palette-disabled" | "b4-shortcuts" => {
            let trigger = shell.read(cx).search.focus_handle(cx);
            trigger.focus(w, cx);
            let _ = w.draw(cx);
            press_key("j", w, cx);
            assert!(shell.read(cx).harness_b4_single_key_idle());
            press_key("ctrl-k", w, cx);
            assert!(shell.read(cx).prompt.focus_handle(cx).is_focused(w));
            let _ = w.draw(cx);
            press_key("down", w, cx);
            assert_eq!(shell.read(cx).harness_b4_palette_selected(), 1);
            press_key("up", w, cx);
            assert_eq!(shell.read(cx).harness_b4_palette_selected(), 0);
            press_key("escape", w, cx);
            assert!(trigger.is_focused(w));
            if id == "b4-shortcuts" {
                let focus = shell.read(cx).focus.clone();
                focus.focus(w, cx);
                let _ = w.draw(cx);
                press_key("?", w, cx);
                assert!(shell.read(cx).harness_b4_help_is_list());
                let _ = w.draw(cx);
                assert!(shell.read(cx).harness_help_scroll_focus(w));
                if shell.read(cx).harness_detail_has_overflow() {
                    press_key("pagedown", w, cx);
                    press_key("end", w, cx);
                    let _ = w.draw(cx);
                    assert!(shell.read(cx).harness_detail_at_bottom());
                    println!("UI_B4_CHECK shortcut_help_scrolls_to_last_group=true");
                }
                press_key("escape", w, cx);
                assert!(focus.is_focused(w));
                let _ = w.draw(cx);
                press_key("?", w, cx);
                println!("UI_B4_CHECK shortcut_help_focus_restores=true");
            } else {
                press_key("ctrl-k", w, cx);
                if id == "b4-palette-search" {
                    shell.update(cx, |shell, cx| {
                        shell.harness_b4_palette_query("归档", w, cx);
                    });
                } else if id == "b4-palette-disabled" {
                    shell.update(cx, |shell, cx| {
                        shell.harness_b4_palette_query("归档", w, cx);
                        shell.harness_b4_show_disabled(cx);
                    });
                }
            }
            println!(
                "UI_B4_CHECK input_single_key_guard=true palette_arrow_keys=true escape_restores=true"
            );
            true
        }
        "b4-partial" | "b4-offline" => true,
        "b4-account-menu" => menu(
            "b4-account",
            &["同步此账户", "新建文件夹", "账户设置"],
            shell,
            w,
            cx,
        ),
        "b4-tool-menu" => menu(
            "b4-tool-directory",
            &["打开工具", "固定到图标栏"],
            shell,
            w,
            cx,
        ),
        "b4-rule-menu" => recovery::rule_menu(shell, w, cx),
        "b4-contact-menu" => menu_kind("b4-tool-Contact", "查看联系人", shell, w, cx),
        "b4-rule-confirm" => {
            capture_tool_confirmation("b4-tool-LocalRule", Id::ApplyRule, shell, w, cx)
        }
        "b4-task-menu" => menu_kind("b4-tool-Task", "编辑", shell, w, cx),
        "b4-label-menu" => label_menu_keyboard(shell, w, cx),
        "b4-temp-address-menu" => menu_kind("b4-tool-TempAddress", "查看地址", shell, w, cx),
        "b4-temp-mail-menu" => menu_kind("b4-tool-TempInboxMail", "复制验证码", shell, w, cx),
        "b4-temp-delete-confirm" => {
            capture_tool_confirmation("b4-tool-TempAddress", Id::DeleteTempAddress, shell, w, cx)
        }
        _ => false,
    };
    (stage, done)
}

fn label_menu_keyboard(shell: &Entity<Shell>, w: &mut Window, cx: &mut App) -> bool {
    let Some(label) = shell.read(cx).harness_existing_label_focus() else {
        return false;
    };
    let Some(start) = w.focused(cx) else {
        return false;
    };
    let _ = w.draw(cx);
    for _ in 0..4 {
        press_key("tab", w, cx);
        let _ = w.draw(cx);
    }
    assert!(label.is_focused(w));
    press_key("tab", w, cx);
    assert!(start.is_focused(w));
    let _ = w.draw(cx);
    press_key("shift-tab", w, cx);
    assert!(label.is_focused(w));
    let _ = w.draw(cx);
    press_key("shift-f10", w, cx);
    let Some((_, items)) = shell.read(cx).harness_menu_signature() else {
        panic!("标签焦点未打开菜单");
    };
    assert_eq!(
        items.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
        ["标记标签", "取消标签"]
    );
    let _ = w.draw(cx);
    press_key("escape", w, cx);
    assert!(label.is_focused(w));
    let _ = w.draw(cx);
    press_key("shift-f10", w, cx);
    println!("UI_B4_CHECK label_tab_cycle=true label_context_escape_restores=true");
    true
}

fn capture_tool_confirmation(
    target: &str,
    action: Id,
    shell: &Entity<Shell>,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(bounds) = polish::target(target) else {
        return false;
    };
    polish::click(bounds.center(), MouseButton::Right, w, cx);
    let shell_state = shell.read(cx);
    let expected = action.spec().label(shell_state.i18n);
    let Some((_, items)) = shell_state.harness_menu_signature() else {
        return false;
    };
    let Some(index) = items
        .iter()
        .position(|(label, enabled)| *enabled && *label == expected)
    else {
        return false;
    };
    for _ in 0..index {
        let _ = w.draw(cx);
        press_key("down", w, cx);
    }
    if shell.read(cx).harness_menu_current() != Some((expected, None)) {
        return false;
    }
    let _ = w.draw(cx);
    press_key("enter", w, cx);
    true
}

fn menu_kind(
    target: &str,
    expected: &str,
    shell: &Entity<Shell>,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(bounds) = polish::target(target) else {
        return false;
    };
    polish::click(bounds.center(), MouseButton::Right, w, cx);
    let Some((_, items)) = shell.read(cx).harness_menu_signature() else {
        return false;
    };
    assert!(
        items.iter().any(|(label, _)| *label == expected),
        "{items:?}"
    );
    println!("UI_B4_MENU {target} {items:?}");
    true
}

fn menu(
    target: &str,
    labels: &[&str],
    shell: &Entity<Shell>,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(bounds) = polish::target(target) else {
        return false;
    };
    polish::click(bounds.center(), MouseButton::Right, w, cx);
    let Some((_, items)) = shell.read(cx).harness_menu_signature() else {
        return false;
    };
    assert_eq!(items.len(), labels.len(), "{items:?}");
    assert!(
        items
            .iter()
            .zip(labels)
            .all(|((label, _), expected)| expected.is_empty() || label == expected),
        "{items:?}"
    );
    println!("UI_B4_MENU {target} {items:?}");
    true
}
