//! AI 清理菜单和账户恢复深链的窗口内夹具。
use crate::{
    actions::catalog::ActionId as Id,
    harness::{
        Scenario, b3, polish,
        window::{enable_fixture_input, press_key, target},
    },
    views::{Pane, Shell},
};
use gpui_kit::{App, Entity, MouseButton, Window};
use mailbox_service::runtime::{SyncConnection, SyncCoverage, SyncFolderScope};

pub(super) fn rule_menu(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some((row, more)) =
        polish::target("b4-tool-LocalRule").zip(polish::target("b5a-rule-more"))
    else {
        return false;
    };
    polish::click(row.center(), MouseButton::Right, window, cx);
    let Some(expected) = shell.read(cx).harness_menu_signature() else {
        return false;
    };
    assert_eq!(expected.1.len(), 7);
    assert_eq!(expected.1[1], ("立即对现有邮件应用", false));
    assert_eq!(expected.1[4], ("下移", false));
    let _ = window.draw(cx);
    press_key("escape", window, cx);
    let _ = window.draw(cx);
    polish::click(more.center(), MouseButton::Left, window, cx);
    assert_eq!(shell.read(cx).harness_menu_signature(), Some(expected));
    println!("UI_B4_CHECK rule_menu_disabled_and_more_match=true");
    true
}

pub(super) fn step(
    scenario: Scenario,
    stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(u8, bool)> {
    match scenario.id.trim_end_matches("-dark") {
        "b4-cleanup-menu" => Some(cleanup(scenario, stage, shell, window, cx)),
        "b4-palette-empty-folder" => Some(palette_empty_folder(stage, shell, window, cx)),
        "b4-reconnect" => Some(reconnect(stage, shell, window, cx)),
        "b4-partial-long" => Some(partial_long(stage, shell, window, cx)),
        _ => None,
    }
}

fn palette_empty_folder(
    stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    if stage == 0 {
        shell.update(cx, |shell, cx| {
            shell.query.scope =
                crate::state::MailScope::Folder(crate::harness::fixtures::TRASH.to_string());
            shell.focus.focus(window, cx);
            cx.notify();
        });
        let _ = window.draw(cx);
        press_key("ctrl-k", window, cx);
        shell.update(cx, |shell, cx| {
            shell.harness_b4_palette_query("清空", window, cx);
        });
        return (1, false);
    }
    if stage == 1 {
        let _ = window.draw(cx);
        press_key("enter", window, cx);
        return (2, false);
    }
    let ready = shell.read(cx).harness_empty_confirmation();
    if ready {
        println!("UI_B4_CHECK palette_folder_danger_enters_confirmation=true");
    }
    (stage, ready)
}

fn partial_long(stage: u8, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> (u8, bool) {
    let account = shell.read(cx).state.accounts[0].account_id.clone();
    if stage == 0 {
        shell.update(cx, |shell, cx| {
            shell.layout.narrow = Pane::Sidebar;
            shell.state.sync_coverage.insert(
                account.clone(),
                SyncCoverage {
                    completed: vec![SyncFolderScope {
                        id: "inbox".into(),
                        name: "Inbox".into(),
                        error_code: None,
                    }],
                    retry: (1..=24)
                        .map(|number| SyncFolderScope {
                            id: number.to_string(),
                            name: format!("Archive/Research-{number:02}"),
                            error_code: Some("SYNC_TIMEOUT".into()),
                        })
                        .collect(),
                    last_success_at_epoch_secs: Some(1_796_434_200),
                    cache_readable: true,
                    ..SyncCoverage::default()
                },
            );
            shell.open_sync_details(&account, cx);
            cx.notify();
        });
        return (1, false);
    }
    let _ = window.draw(cx);
    let Some((focus, scroll)) = shell.read(cx).harness_sync_scope_scroll(&account) else {
        return (stage, false);
    };
    let Some(header) = target("b5a-sync-last-success") else {
        return (stage, false);
    };
    let max = scroll.max_offset().y;
    assert!(max > gpui_kit::px(0.), "需有清单溢出");
    assert!(header.y < scroll.bounds().top());
    focus.focus(window, cx);
    let _ = window.draw(cx);
    press_key("end", window, cx);
    let _ = window.draw(cx);
    assert_eq!(scroll.offset().y, -max);
    assert_eq!(target("b5a-sync-last-success"), Some(header));
    println!(
        "UI_B4_CHECK sync_scope_scrolls_independently=true offset={:?}",
        scroll.offset().y
    );
    press_key("home", window, cx);
    (stage, true)
}

fn cleanup(
    scenario: Scenario,
    stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    let fixture = Scenario {
        id: "b3-ai-main",
        ..scenario
    };
    if stage == 0 {
        let ready = b3::stage(fixture, shell, window, cx);
        return (u8::from(ready), false);
    }
    if stage == 2 {
        assert!(!b3::stage(fixture, shell, window, cx));
        shell.update(cx, |shell, cx| {
            shell.harness_b4_focus_ai_cleanup(window, cx);
        });
        let _ = window.draw(cx);
        press_key("u", window, cx);
        assert!(b3::stage(fixture, shell, window, cx));
        println!("UI_B4_CHECK cleanup_menu_skip_then_key_undo=true");
        return (3, false);
    }
    let _ = window.draw(cx);
    let Some(bounds) = polish::target("b4-tool-CleanupMessage") else {
        return (stage, false);
    };
    enable_fixture_input();
    polish::click(bounds.center(), MouseButton::Right, window, cx);
    let view = shell.read(cx);
    let Some((_, items)) = view.harness_menu_signature() else {
        return (stage, false);
    };
    let actions = [
        Id::CleanupKeep,
        Id::CleanupSkip,
        Id::CleanupUndo,
        Id::CleanupTrash,
    ];
    let keys = view.harness_menu_shortcuts().expect("AI 清理菜单键位");
    assert_eq!(keys.len(), actions.len());
    assert!(
        keys.iter()
            .zip(actions)
            .all(|(key, id)| *key == id.spec().keys())
    );
    assert_eq!(items.len(), actions.len());
    assert!(!items[2].1);
    if stage == 1 {
        press_key("down", window, cx);
        assert_eq!(shell.read(cx).harness_menu_current(), Some(("跳过", None)));
        press_key("enter", window, cx);
        return (2, false);
    }
    println!("UI_B4_CHECK cleanup_menu_shortcuts=true cleanup_undo_unavailable=true");
    println!("UI_B4_MENU b4-cleanup {items:?}");
    (stage, true)
}

fn reconnect(stage: u8, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> (u8, bool) {
    if stage == 0 {
        shell.update(cx, |shell, cx| {
            let account = shell.state.accounts[1].account_id.clone();
            shell.layout.narrow = Pane::Sidebar;
            shell.open_sync_details(&account, cx);
            shell.state.sync_coverage.insert(
                account,
                SyncCoverage {
                    connection: SyncConnection::NeedsAuth,
                    cache_readable: true,
                    ..SyncCoverage::default()
                },
            );
            cx.notify();
        });
        return (1, false);
    }
    if stage == 1 {
        let _ = window.draw(cx);
        let Some(position) = target("b4-reconnect") else {
            return (stage, false);
        };
        enable_fixture_input();
        polish::click(position, MouseButton::Left, window, cx);
        return (2, false);
    }
    let ready = shell.read(cx).harness_b2_profile_matches(window, cx);
    if ready {
        println!("UI_B4_CHECK reconnect_targets_account=true");
    }
    (stage, ready)
}
