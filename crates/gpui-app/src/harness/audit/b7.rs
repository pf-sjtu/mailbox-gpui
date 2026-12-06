//! 真实下拉菜单在私有窗口内的键盘验收及合成撰写资料。
use crate::harness::{Scenario, View, fixtures, window::press_key};
use crate::views::{SettingsTab, Shell, WorkspaceRoute};
use gpui_kit::{App, Bounds, ElementId, Entity, FocusHandle, Pixels, Window};
use mailbox_core::{AppResult, MailTemplate, Signature};
use mailbox_service::ui_harness::MailboxStore;
use std::{cell::RefCell, collections::HashMap};
use uuid::Uuid;

thread_local! {
    static TARGETS: RefCell<HashMap<String, (FocusHandle, Bounds<Pixels>)>> = RefCell::default();
}

pub(crate) fn record_dropdown_focus(id: &ElementId, focus: &FocusHandle, bounds: Bounds<Pixels>) {
    TARGETS.with_borrow_mut(|handles| handles.insert(id.to_string(), (focus.clone(), bounds)));
}

pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    let (light, dark, view) = match id.trim_end_matches("-dark") {
        "b7-accounts" => (
            "b7-accounts",
            "b7-accounts-dark",
            View::Workspace(WorkspaceRoute::Settings(SettingsTab::Accounts)),
        ),
        "b7-reader" => (
            "b7-reader",
            "b7-reader-dark",
            View::Reader(fixtures::MARKETING),
        ),
        "b7-categories" => ("b7-categories", "b7-categories-dark", View::List),
        "b7-layout" => ("b7-layout", "b7-layout-dark", View::List),
        "b7-rules" => (
            "b7-rules",
            "b7-rules-dark",
            View::Workspace(WorkspaceRoute::Rules),
        ),
        "b7-compose-account" => (
            "b7-compose-account",
            "b7-compose-account-dark",
            View::ComposeEmpty,
        ),
        "b7-compose-identity" => (
            "b7-compose-identity",
            "b7-compose-identity-dark",
            View::ComposeEmpty,
        ),
        "b7-compose-signature" => (
            "b7-compose-signature",
            "b7-compose-signature-dark",
            View::ComposeEmpty,
        ),
        "b7-compose-template" => (
            "b7-compose-template",
            "b7-compose-template-dark",
            View::ComposeEmpty,
        ),
        "b7-compose-send" => (
            "b7-compose-send",
            "b7-compose-send-dark",
            View::ComposeEmpty,
        ),
        "b7-compose-attachments" => (
            "b7-compose-attachments",
            "b7-compose-attachments-dark",
            View::ComposeEmpty,
        ),
        "b7-compose-format" => (
            "b7-compose-format",
            "b7-compose-format-dark",
            View::ComposeEmpty,
        ),
        _ => return None,
    };
    Some((if id.ends_with("-dark") { dark } else { light }, view))
}

pub(super) fn seed_compose(store: &MailboxStore, account: Uuid) -> AppResult<()> {
    for (index, name) in [(1, "日常签名"), (2, "对外签名")] {
        store.upsert_signature(&Signature {
            id: Uuid::from_u128(0xb710 + index),
            account_id: account,
            name: name.into(),
            text_body: "Studio".into(),
            html_body: None,
        })?;
    }
    for (index, name) in [(1, "会议安排"), (2, "事项跟进")] {
        store.upsert_mail_template(&MailTemplate {
            id: Uuid::from_u128(0xb720 + index),
            account_id: account,
            name: name.into(),
            subject: name.into(),
            text_body: "合成示例".into(),
            html_body: None,
        })?;
    }
    Ok(())
}

pub(super) fn exercise(
    scenario: Scenario,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) {
    let scene = scenario.id.trim_end_matches("-dark");
    if scene.starts_with("b7-compose-") {
        let picker = matches!(
            scene,
            "b7-compose-account"
                | "b7-compose-identity"
                | "b7-compose-signature"
                | "b7-compose-template"
        );
        shell.update(cx, |shell, cx| {
            shell.harness_b7_compose(picker, scene == "b7-compose-send", window, cx);
        });
    }
    let _ = window.draw(cx);
    let trigger = match scene {
        "b7-accounts" => "account-more-anchor-0",
        "b7-reader" => "reader-more-anchor",
        "b7-categories" => "category-more-anchor",
        "b7-layout" => "pane-layout-anchor",
        "b7-rules" => "rule-account-anchor",
        "b7-compose-account" => "compose-account-anchor",
        "b7-compose-identity" => "compose-identity-anchor",
        "b7-compose-signature" => "compose-signature-anchor",
        "b7-compose-template" => "compose-template-anchor",
        "b7-compose-send" => "send-options-anchor",
        "b7-compose-attachments" => "compact-attachments-anchor",
        "b7-compose-format" => "compose-format-anchor",
        _ => return,
    };
    let Some((focus, bounds)) = TARGETS.with_borrow(|handles| handles.get(trigger).cloned()) else {
        println!("UI_B4_CHECK trigger={trigger} rendered=false");
        return;
    };
    if scene.starts_with("b7-compose-")
        && trigger.starts_with("compose-")
        && trigger != "compose-format-anchor"
    {
        shell.read(cx).harness_b7_scroll_picker(bounds);
        let _ = window.draw(cx);
    }
    let tab_reached = (0..160).any(|_| {
        window.focus_next(cx);
        focus.is_focused(window)
    });
    let mut keyboard = false;
    let mut navigates = false;
    let mut restored = false;
    let mut disabled_guard = None;
    if tab_reached {
        let _ = window.draw(cx);
        press_key("enter", window, cx);
        let _ = window.draw(cx);
        if let Some((start, count)) = shell.read(cx).harness_menu_position() {
            keyboard = true;
            press_key("down", window, cx);
            navigates =
                shell.read(cx).harness_menu_position() == Some(((start + 1) % count, count));
            if scene == "b7-accounts" {
                press_key("up", window, cx);
                press_key("up", window, cx);
                let disabled = shell
                    .read(cx)
                    .harness_menu_current()
                    .is_some_and(|(_, reason)| reason.is_some());
                press_key("enter", window, cx);
                disabled_guard = Some(disabled && shell.read(cx).harness_menu_position().is_some());
            }
            press_key("escape", window, cx);
            restored = focus.is_focused(window) && shell.read(cx).harness_menu_position().is_none();
        }
    }
    println!(
        "UI_B4_CHECK trigger={trigger} tab_reached={tab_reached} keyboard_open={keyboard} arrow_moves={navigates} escape_restored={restored} disabled_guard={disabled_guard:?}"
    );
}
