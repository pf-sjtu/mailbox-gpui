//! B2 在隔离窗口中准备设置与工具验收场景。
use super::{
    Scenario, View,
    window::{press_key, target},
};
use crate::views::{SettingsTab, Shell, WorkspaceRoute};
use gpui_kit::{App, Entity, Window};

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

#[path = "b2_navigation.rs"]
mod navigation;

#[derive(Default)]
struct RegistryAudit {
    deadline: Option<Instant>,
    missed: Vec<&'static str>,
}

thread_local! {
    static REGISTRY_AUDIT: RefCell<RegistryAudit> = RefCell::default();
}

const CASES: &[(&str, &str, WorkspaceRoute)] = &[
    (
        "b2-directory",
        "b2-directory-dark",
        WorkspaceRoute::SettingsHome,
    ),
    (
        "b2-accounts",
        "b2-accounts-dark",
        WorkspaceRoute::Settings(SettingsTab::Accounts),
    ),
    (
        "b2-mail",
        "b2-mail-dark",
        WorkspaceRoute::Settings(SettingsTab::Sync),
    ),
    (
        "b2-appearance",
        "b2-appearance-dark",
        WorkspaceRoute::Settings(SettingsTab::Appearance),
    ),
    (
        "b2-privacy",
        "b2-privacy-dark",
        WorkspaceRoute::Settings(SettingsTab::Security),
    ),
    (
        "b2-ai",
        "b2-ai-dark",
        WorkspaceRoute::Settings(SettingsTab::Ai),
    ),
    (
        "b2-ai-status-matrix",
        "b2-ai-status-matrix-dark",
        WorkspaceRoute::Settings(SettingsTab::Ai),
    ),
    (
        "b2-advanced",
        "b2-advanced-dark",
        WorkspaceRoute::Settings(SettingsTab::Agents),
    ),
    ("b2-search", "b2-search-dark", WorkspaceRoute::SettingsHome),
    (
        "b2-search-focus",
        "b2-search-focus-dark",
        WorkspaceRoute::SettingsHome,
    ),
    (
        "b2-unsaved",
        "b2-unsaved-dark",
        WorkspaceRoute::Settings(SettingsTab::Signatures),
    ),
    (
        "b2-unsaved-choices",
        "b2-unsaved-choices-dark",
        WorkspaceRoute::Settings(SettingsTab::Signatures),
    ),
    (
        "b2-signature-persist",
        "b2-signature-persist-dark",
        WorkspaceRoute::Settings(SettingsTab::Signatures),
    ),
    (
        "b2-deeplinks",
        "b2-deeplinks-dark",
        WorkspaceRoute::SettingsHome,
    ),
    (
        "b2-notification-controls",
        "b2-notification-controls-dark",
        WorkspaceRoute::Settings(SettingsTab::Notifications),
    ),
    (
        "b2-key-controls",
        "b2-key-controls-dark",
        WorkspaceRoute::Settings(SettingsTab::Security),
    ),
    (
        "b2-registry",
        "b2-registry-dark",
        WorkspaceRoute::SettingsHome,
    ),
    ("b2-tools", "b2-tools-dark", WorkspaceRoute::Tools),
    ("b2-tools-pin", "b2-tools-pin-dark", WorkspaceRoute::Tools),
];

pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    CASES.iter().find_map(|&(light, dark, route)| {
        let matched = if id == light {
            light
        } else if id == dark {
            dark
        } else {
            return None;
        };
        Some((matched, View::Workspace(route)))
    })
}

pub(super) fn final_route(id: &str) -> Option<WorkspaceRoute> {
    match id.trim_end_matches("-dark") {
        "b2-search-focus" => Some(WorkspaceRoute::Settings(SettingsTab::Security)),
        "b2-unsaved-choices" => Some(WorkspaceRoute::SettingsHome),
        "b2-deeplinks" => Some(WorkspaceRoute::Settings(SettingsTab::Sync)),
        "b2-registry" => Some(WorkspaceRoute::Unsubscribe),
        _ => None,
    }
}

pub(super) fn step(
    scenario: Scenario,
    mut stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    let id = scenario.id.trim_end_matches("-dark");
    if id == "b2-unsaved-choices" {
        return signature_choices(stage, shell, window, cx);
    }
    if id == "b2-deeplinks" {
        return deep_links(stage, shell, window, cx);
    }
    if id == "b2-registry" {
        return verify_registry(stage, shell, window, cx);
    }
    if id == "b2-ai-status-matrix" {
        let ready = shell.update(cx, |shell, cx| shell.harness_b2_ai_status(stage, cx));
        if ready {
            println!("UI_B2_CHECK saved_ai_status_matrix=true");
        } else {
            let _ = window.draw(cx);
        }
        return (stage + u8::from(!ready), ready);
    }
    if id == "b2-signature-persist" {
        return shell.update(cx, |shell, cx| {
            shell.harness_b2_signature_persist(stage, window, cx)
        });
    }
    let done = match id {
        "b2-directory" => {
            if scenario.width == 480 {
                navigation::verify_settings_directory(shell, window, cx);
            }
            true
        }
        "b2-search" | "b2-search-focus" => {
            return verify_search(id, stage, shell, window, cx);
        }
        "b2-notification-controls" | "b2-key-controls" => {
            let setting = if id == "b2-notification-controls" {
                "settings.mail.account-alerts"
            } else {
                "settings.privacy.keys"
            };
            if stage == 0 {
                shell.update(cx, |shell, cx| shell.open_setting(setting, window, cx));
                stage = 1;
                false
            } else {
                let focused = shell
                    .read(cx)
                    .harness_b2_anchor_focused(setting, window, cx);
                if focused {
                    println!("UI_B2_CHECK target_setting_focused={setting}");
                }
                focused
            }
        }
        "b2-unsaved" => {
            if stage == 0 {
                let ready =
                    shell.update(cx, |shell, cx| shell.harness_b2_edit_signature(window, cx));
                if ready {
                    stage = 1;
                }
                false
            } else if stage == 1 && shell.read(cx).harness_b2_cancel_focused(window, cx) {
                press_key("escape", window, cx);
                assert!(shell.read(cx).harness_b2_signature_focused(window, cx));
                shell.update(cx, |shell, cx| {
                    shell.navigate(WorkspaceRoute::SettingsHome, window, cx);
                });
                stage = 2;
                false
            } else {
                let ready = stage == 2 && shell.read(cx).harness_b2_cancel_focused(window, cx);
                if ready {
                    println!("UI_B2_CHECK cancel_default=true escape_restored=true");
                }
                ready
            }
        }
        "b2-tools-pin" => return navigation::tool_pin(stage, scenario.width, shell, window, cx),
        _ => true,
    };
    (stage, done)
}

fn verify_search(
    id: &str,
    stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    if stage == 0 {
        shell.update(cx, |shell, cx| shell.harness_b2_search(window, cx));
        return (1, false);
    }
    if id == "b2-search" {
        return (stage, true);
    }
    if stage == 1 {
        press_key("enter", window, cx);
        return (2, false);
    }
    let (pending, focused, viewport, offset) = shell.read(cx).harness_b2_quota_layout(window, cx);
    let measured = target("storage-limit");
    let margin = gpui_kit::px(15.);
    let in_view = measured.is_some_and(|point| {
        point.y - margin >= viewport.top() && point.y + margin <= viewport.bottom()
    });
    let ready = !pending && focused && in_view && offset < gpui_kit::px(0.);
    if ready {
        println!("UI_B2_CHECK quota_field_focused_and_in_view=true offset={offset:?}");
    } else if stage == 12 {
        eprintln!(
            "UI_B2_STATE quota pending={pending} focused={focused} viewport={viewport:?} field={measured:?} offset={offset:?}"
        );
    }
    (stage.saturating_add(1), ready)
}

fn verify_registry(
    stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    let entries = crate::views::settings::search_settings("");
    let index = usize::from(stage / 2);
    let Some(entry) = entries.get(index) else {
        REGISTRY_AUDIT.with_borrow(|audit| {
            assert!(
                audit.missed.is_empty(),
                "settings anchors missed: {:?}",
                audit.missed
            );
        });
        println!("UI_B2_CHECK settings_registry_targets={}", entries.len());
        return (stage, true);
    };
    if stage.is_multiple_of(2) {
        println!("UI_B2_TARGET {} {}", index + 1, entry.id);
        REGISTRY_AUDIT.with_borrow_mut(|audit| {
            audit.deadline = Some(Instant::now() + Duration::from_millis(900));
        });
        shell.update(cx, |shell, cx| shell.open_setting(entry.id, window, cx));
        let _ = window.draw(cx);
        return (stage + 1, false);
    }
    let focused = shell
        .read(cx)
        .harness_b2_anchor_focused(entry.id, window, cx);
    let missed = !focused
        && REGISTRY_AUDIT.with_borrow_mut(|audit| {
            if audit
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                audit.missed.push(entry.id);
                println!("UI_B2_TARGET_MISSED {}", entry.id);
                true
            } else {
                false
            }
        });
    (stage + u8::from(focused || missed), false)
}

fn deep_links(stage: u8, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> (u8, bool) {
    let advanced = match stage {
        0 => {
            shell.update(cx, |shell, cx| shell.harness_b2_open_profile(window, cx));
            true
        }
        1 if shell.read(cx).harness_b2_profile_matches(window, cx) => {
            shell.update(cx, |shell, cx| {
                shell.harness_b2_prepare_identity(window, cx);
            });
            true
        }
        2 => shell.update(cx, |shell, cx| {
            shell.harness_b2_follow_compose_identity(window, cx)
        }),
        3 if shell
            .read(cx)
            .harness_b2_compose_identity_matches(window, cx) =>
        {
            shell.update(cx, |shell, cx| shell.harness_b2_follow_sync(window, cx));
            true
        }
        4 if shell.read(cx).harness_b2_sync_matches(window, cx) => {
            println!(
                "UI_B2_CHECK account_scope=true compose_identity=true sync_setting_focused=true"
            );
            return (4, true);
        }
        _ => false,
    };
    (stage + u8::from(advanced), false)
}

fn signature_choices(
    stage: u8,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> (u8, bool) {
    const NAME: &str = "B2 local fixture signature";
    match stage {
        0 | 3 => {
            let draft = if stage == 0 {
                "Discard this fixture"
            } else {
                NAME
            };
            let ready = shell.update(cx, |shell, cx| {
                shell.harness_b2_signature_draft(Some(draft), window, cx)
            });
            (stage + u8::from(ready), false)
        }
        1 | 4 if shell.read(cx).harness_b2_cancel_focused(window, cx) => {
            let _ = window.draw(cx);
            press_key("tab", window, cx);
            if stage == 4 {
                press_key("tab", window, cx);
            }
            press_key("enter", window, cx);
            (stage + 1, false)
        }
        2 if shell.read(cx).route == WorkspaceRoute::SettingsHome => {
            assert!(shell.read(cx).harness_b2_signature_result(None, cx));
            shell.update(cx, |shell, cx| {
                shell.navigate(
                    WorkspaceRoute::Settings(SettingsTab::Signatures),
                    window,
                    cx,
                );
            });
            (3, false)
        }
        5 if shell.read(cx).route == WorkspaceRoute::SettingsHome => {
            assert!(shell.read(cx).harness_b2_signature_result(Some(NAME), cx));
            println!("UI_B2_CHECK discard_restored=true save_finished_before_leaving=true");
            (5, true)
        }
        _ => (stage, false),
    }
}
