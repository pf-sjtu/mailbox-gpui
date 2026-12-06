//! 非邮件工作区与界面状态的合成截图场景。
mod b7;
pub(crate) use b7::record_dropdown_focus;

use super::{
    Scenario, View,
    window::{point_at, press_key},
    workspace_contract,
};
use crate::views::{Pane, SettingsTab, Shell, WorkspaceRoute, harness_contracts::Contract};
use gpui_kit::{App, Entity, Window};
use mailbox_core::{
    AppResult, Contact, ContactEmail, ContactEmailKind, ContactRecord, ContactSource, TaskItem,
    TaskPriority, TaskStatus, TempMailLocalAddress,
};
use mailbox_service::ui_harness::MailboxStore;
use std::time::Duration;
use uuid::Uuid;

pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    use WorkspaceRoute::Settings;
    if let Some(scene) = b7::scene(id) {
        return Some(scene);
    }
    let scene = match id {
        "audit-tools-restored" => ("audit-tools-restored", WorkspaceRoute::Tools),
        "audit-tools-restored-dark" => ("audit-tools-restored-dark", WorkspaceRoute::Tools),
        "settings-accounts-dark" => ("settings-accounts-dark", Settings(SettingsTab::Accounts)),
        "audit-settings-directory" => ("audit-settings-directory", Settings(SettingsTab::Accounts)),
        "audit-settings-directory-dark" => (
            "audit-settings-directory-dark",
            Settings(SettingsTab::Accounts),
        ),
        "en-US-audit-settings-ai" => ("en-US-audit-settings-ai", Settings(SettingsTab::Ai)),
        "en-US-audit-settings-accounts" => (
            "en-US-audit-settings-accounts",
            Settings(SettingsTab::Accounts),
        ),
        "en-US-audit-contacts" => ("en-US-audit-contacts", WorkspaceRoute::Contacts),
        "en-US-audit-tasks" => ("en-US-audit-tasks", WorkspaceRoute::Tasks),
        "settings-appearance-dark" => (
            "settings-appearance-dark",
            Settings(SettingsTab::Appearance),
        ),
        "workspace-ai-dark" => ("workspace-ai-dark", WorkspaceRoute::AiCenter),
        "workspace-rules-dark" => ("workspace-rules-dark", WorkspaceRoute::Rules),
        "workspace-rules-empty-dark" => ("workspace-rules-empty-dark", WorkspaceRoute::Rules),
        "audit-ai-cleanup" => {
            return Some(("audit-ai-cleanup", View::Contract(Contract::RuleAndCleanup)));
        }
        "audit-ai-cleanup-dark" => {
            return Some((
                "audit-ai-cleanup-dark",
                View::Contract(Contract::RuleAndCleanup),
            ));
        }
        "compose-account-dark" => return Some(("compose-account-dark", View::ComposeAccount)),
        "compose-empty-dark" => return Some(("compose-empty-dark", View::ComposeEmpty)),
        _ => {
            if let Some(name) = STATUS_SCENES.iter().copied().find(|name| *name == id) {
                return Some((name, View::List));
            }
            let name = DARK_WORKSPACE_SCENES
                .iter()
                .copied()
                .find(|name| *name == id)?;
            return workspace_contract(name.strip_suffix("-dark")?).map(|(_, view)| (name, view));
        }
    };
    Some((scene.0, View::Workspace(scene.1)))
}

const DARK_WORKSPACE_SCENES: &[&str] = &[
    "workspace-contacts-dark",
    "workspace-tasks-dark",
    "workspace-tempmail-dark",
    "settings-sync-dark",
    "settings-notifications-dark",
    "settings-signatures-dark",
    "settings-security-dark",
    "settings-ai-dark",
    "settings-agents-dark",
    "agent-confirm-dark",
    "settings-tempmail-dark",
    "settings-stats-dark",
    "settings-unsubscribe-dark",
];

const STATUS_SCENES: &[&str] = &[
    "audit-inbox-list",
    "audit-inbox-list-dark",
    "audit-palette",
    "audit-palette-dark",
    "audit-shortcuts",
    "audit-shortcuts-dark",
    "audit-lock",
    "audit-lock-dark",
    "audit-loading",
    "audit-loading-dark",
    "audit-loading-long",
    "audit-loading-long-dark",
    "audit-loading-cancelled",
    "audit-loading-cancelled-dark",
    "audit-list-empty",
    "audit-list-empty-dark",
    "audit-list-error",
    "audit-list-error-dark",
    "audit-sync-partial",
    "audit-sync-partial-dark",
    "audit-sync-offline",
    "audit-sync-offline-dark",
    "audit-folder-tree",
    "audit-folder-tree-dark",
    "audit-error-details",
    "audit-error-details-dark",
];

pub(super) fn prepare(scenario: Scenario, shell: &mut Shell) {
    if scenario.id.starts_with("b7-categories") {
        shell.layout.resize(Pane::List, 280.);
    }
    if std::env::var_os("MAILBOX_UI_AUDIT_EXIT").is_some()
        && scenario.width == 480
        && matches!(
            scenario.id.trim_end_matches("-dark"),
            "menu-folder" | "empty-trash-confirm" | "empty-role-confirm"
        )
    {
        shell.layout.narrow = Pane::Sidebar;
    }
}

pub(super) fn stage(
    scenario: Scenario,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let name = scenario.id.trim_end_matches("-dark");
    if name.starts_with("b7-") {
        b7::exercise(scenario, shell, window, cx);
        return true;
    }
    match name {
        "audit-palette" => press_key("ctrl-k", window, cx),
        "audit-shortcuts" => press_key("?", window, cx),
        "audit-settings-directory" if scenario.width == 480 => {
            point_at(
                window,
                cx,
                gpui_kit::point(gpui_kit::px(424.), gpui_kit::px(64.)),
                true,
            );
        }
        "audit-error-details" => {
            return super::polish::show_partial_empty(shell, window, cx, true);
        }
        "audit-loading-long" | "audit-loading-cancelled" => {
            shell.update(cx, Shell::harness_long_mail_read);
            let _ = window.draw(cx);
            let Some(cancel) = super::window::target("cancel-mail-load") else {
                return false;
            };
            super::window::enable_fixture_input();
            point_at(window, cx, cancel, true);
            assert!(shell.read(cx).harness_mail_load_cancelled());
            if name == "audit-loading-long" {
                shell.update(cx, Shell::harness_long_mail_read);
            }
            println!("UI_B4_CHECK long_mail_load_cancelled=true");
        }
        "audit-lock" | "audit-loading" | "audit-list-empty" | "audit-list-error"
        | "audit-sync-partial" | "audit-sync-offline" | "audit-folder-tree" => {
            shell.update(cx, |shell, cx| {
                match name {
                    "audit-lock" => shell.locked = true,
                    "audit-loading" => {
                        shell.state.messages.clear();
                        shell.list_pending = true;
                    }
                    "audit-list-empty" => {
                        shell.state.messages.clear();
                        shell.list_pending = false;
                        shell.list_error = None;
                    }
                    "audit-list-error" => {
                        shell.state.messages.clear();
                        shell.list_error =
                            Some("连接超时，请检查网络后重试 / Connection timed out".into());
                    }
                    "audit-folder-tree" => shell.layout.narrow = Pane::Sidebar,
                    _ => {
                        let text = if name == "audit-sync-partial" {
                            "部分文件夹同步未完成：Archive/Research — 连接超时。"
                        } else {
                            "网络不可用，无法连接到邮件服务器 / Network unavailable"
                        };
                        if let Some(account) = shell.state.accounts.first() {
                            shell
                                .state
                                .sync_errors
                                .insert(account.account_id.clone(), text.into());
                        }
                        shell.layout.narrow = Pane::Sidebar;
                    }
                }
                cx.notify();
            });
        }
        _ => return false,
    }
    true
}

pub(super) fn schedule_exit(cx: &mut App) {
    if std::env::var_os("MAILBOX_UI_AUDIT_EXIT").is_none() {
        return;
    }
    let delay = std::env::var("MAILBOX_UI_AUDIT_EXIT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1500)
        .clamp(1500, 120_000);
    let timer = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        timer.timer(Duration::from_millis(delay)).await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

#[allow(clippy::too_many_lines, reason = "各工作区的合成记录按场景集中声明")]
pub(super) fn seed_workspaces(
    store: &MailboxStore,
    scenario: Scenario,
    primary: Uuid,
    secondary: Uuid,
) -> AppResult<()> {
    let name = scenario.id.trim_end_matches("-dark");
    if name.starts_with("b7-compose-") {
        b7::seed_compose(store, primary)?;
    }
    if matches!(name, "workspace-contacts" | "en-US-audit-contacts") {
        for (index, (account_id, name, email, organization)) in [
            (
                primary,
                "陈嘉宜 · 区域现场协调",
                "jiayi.chen@example.test",
                "港湾物流",
            ),
            (
                primary,
                "Morgan Ellis — Vendor Operations and Regional Support",
                "morgan.ellis@example.test",
                "Northbank Operations",
            ),
            (
                secondary,
                "Jamie Lin",
                "jamie.lin@example.test",
                "Field Research",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let id = Uuid::from_u128(0x8400 + index as u128);
            store.upsert_contact(&ContactRecord {
                contact: Contact {
                    id,
                    account_id,
                    display_name: name.into(),
                    family_name: None,
                    given_name: None,
                    sort_key: name.into(),
                    source: ContactSource::Manual,
                    organization: Some(organization.into()),
                    title: None,
                    notes: None,
                    vip: index == 0,
                    is_deleted: false,
                    rev: 0,
                },
                emails: vec![ContactEmail {
                    id: Uuid::from_u128(0x8410 + index as u128),
                    contact_id: id,
                    address: email.into(),
                    kind: ContactEmailKind::Work,
                    is_primary: true,
                }],
                phones: Vec::new(),
            })?;
        }
    }
    if matches!(name, "workspace-tasks" | "en-US-audit-tasks") {
        for (index, (account_id, title, priority, status)) in [
            (
                primary,
                "和仓储团队核对第二批货物交接清单与异常件处理期限",
                TaskPriority::High,
                TaskStatus::Open,
            ),
            (
                primary,
                "Review consolidated invoice and vendor onboarding requirements",
                TaskPriority::Normal,
                TaskStatus::Open,
            ),
            (
                primary,
                "归档上周的到货凭证",
                TaskPriority::Low,
                TaskStatus::Completed,
            ),
            (
                secondary,
                "Review the regional support mailbox",
                TaskPriority::Normal,
                TaskStatus::Open,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            store.upsert_task(&TaskItem {
                id: Uuid::from_u128(0x8420 + index as u128),
                account_id,
                title: title.into(),
                description: Some("核对来源邮件与时间 / Confirm the owner and schedule".into()),
                due_at_epoch_secs: (index != 1).then_some(1_797_038_400),
                reminder_at_epoch_secs: None,
                priority,
                status,
                completed_at_epoch_secs: (status == TaskStatus::Completed).then_some(1_796_860_800),
                source_account_id: None,
                source_message_id: None,
                rev: 0,
            })?;
        }
    }
    if name == "workspace-tempmail" {
        for (index, (address, label)) in [
            (
                "vendor-sandbox-long-verification-name@example.test",
                "供应商账户验证",
            ),
            ("newsletter-trial@example.test", "Newsletter trial"),
        ]
        .into_iter()
        .enumerate()
        {
            store.upsert_temp_address(&TempMailLocalAddress {
                id: Uuid::from_u128(0x8430 + index as u128),
                address: address.into(),
                domain: "example.test".into(),
                remote_id: None,
                label: Some(label.into()),
                created_epoch_secs: 1_796_860_800,
            })?;
        }
    }
    Ok(())
}
