//! B3 工具工作区独立截图矩阵和几何断言。

use super::{Scenario, View, audit, fixtures, window::target};
use crate::views::{Shell, WorkspaceRoute};
use gpui_kit::{App, Entity, Window, px};
use mailbox_core::AppResult;
use mailbox_service::ui_harness::MailboxStore;

pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    use WorkspaceRoute::{AiCenter, Contacts, MailActivity, Rules, Tasks, TempMail, Unsubscribe};
    macro_rules! scenes {
        ($($tool:literal => $route:ident),+ $(,)?) => {
            match id {
                $(
                    concat!("b3-", $tool, "-main") => Some((concat!("b3-", $tool, "-main"), View::Workspace($route))),
                    concat!("b3-", $tool, "-main-dark") => Some((concat!("b3-", $tool, "-main-dark"), View::Workspace($route))),
                    concat!("b3-", $tool, "-empty") => Some((concat!("b3-", $tool, "-empty"), View::Workspace($route))),
                    concat!("b3-", $tool, "-empty-dark") => Some((concat!("b3-", $tool, "-empty-dark"), View::Workspace($route))),
                    concat!("b3-", $tool, "-error") => Some((concat!("b3-", $tool, "-error"), View::Workspace($route))),
                    concat!("b3-", $tool, "-error-dark") => Some((concat!("b3-", $tool, "-error-dark"), View::Workspace($route))),
                )+
                _ => None,
            }
        };
    }
    match id {
        "b3-contacts-b6-tab-groups" => {
            return Some(("b3-contacts-b6-tab-groups", View::Workspace(Contacts)));
        }
        "b3-contacts-b6-tab-groups-dark" => {
            return Some(("b3-contacts-b6-tab-groups-dark", View::Workspace(Contacts)));
        }
        "b3-contacts-b6-tab-vcards" => {
            return Some(("b3-contacts-b6-tab-vcards", View::Workspace(Contacts)));
        }
        "b3-contacts-b6-tab-vcards-dark" => {
            return Some(("b3-contacts-b6-tab-vcards-dark", View::Workspace(Contacts)));
        }
        "b3-contacts-detail" => return Some(("b3-contacts-detail", View::Workspace(Contacts))),
        "b3-contacts-detail-dark" => {
            return Some(("b3-contacts-detail-dark", View::Workspace(Contacts)));
        }
        "b3-rules-preview" => return Some(("b3-rules-preview", View::Workspace(Rules))),
        "b3-rules-preview-dark" => return Some(("b3-rules-preview-dark", View::Workspace(Rules))),
        "b3-tempmail-detail" => return Some(("b3-tempmail-detail", View::Workspace(TempMail))),
        "b3-tempmail-detail-dark" => {
            return Some(("b3-tempmail-detail-dark", View::Workspace(TempMail)));
        }
        "b3-tempmail-read-error" => {
            return Some(("b3-tempmail-read-error", View::Workspace(TempMail)));
        }
        "b3-tempmail-read-error-dark" => {
            return Some(("b3-tempmail-read-error-dark", View::Workspace(TempMail)));
        }
        _ => {}
    }
    scenes! {
        "tempmail" => TempMail, "ai" => AiCenter, "tasks" => Tasks, "contacts" => Contacts,
        "rules" => Rules, "unsubscribe" => Unsubscribe, "activity" => MailActivity,
    }
}

pub(super) fn base(scenario: Scenario) -> &'static str {
    scenario.id.trim_end_matches("-dark")
}

pub(super) fn seed(
    store: &MailboxStore,
    scenario: Scenario,
    primary: uuid::Uuid,
    secondary: uuid::Uuid,
) -> AppResult<()> {
    let audit_case = match base(scenario) {
        "b3-contacts-main"
        | "b3-contacts-detail"
        | "b3-contacts-b6-tab-groups"
        | "b3-contacts-b6-tab-vcards" => Some("workspace-contacts"),
        "b3-tasks-main" => Some("workspace-tasks"),
        _ => None,
    };
    if let Some(id) = audit_case {
        audit::seed_workspaces(store, Scenario { id, ..scenario }, primary, secondary)?;
    }
    if base(scenario) == "b3-ai-main" {
        store.upsert_message_ai_summary(
            fixtures::REMOTE,
            "这封邮件是定期服务简报，包含产品版本、近期在线培训和订阅信息。Monthly service roundup.",
            1,
            Some("fixture"),
            false,
            chrono::Utc::now().timestamp(),
        )?;
    }
    Ok(())
}

pub(super) fn stage(
    scenario: Scenario,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let ready = shell.update(cx, |shell, cx| {
        shell.harness_b3_stage(base(scenario), fixtures::MARKETING, window, cx)
    });
    if ready && base(scenario).starts_with("b3-contacts-b6-tab-") {
        return contact_tab_keyboard(base(scenario).ends_with("groups"), shell, window, cx);
    }
    ready
}

fn contact_tab_keyboard(
    group: bool,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    use super::window::press_key;

    if shell.read(cx).harness_contact_target(group, window, cx).1 {
        return true;
    }
    shell.update(cx, |shell, cx| shell.harness_contact_tab_start(window, cx));
    for count in 1..=32 {
        let _ = window.draw(cx);
        press_key("tab", window, cx);
        if shell.read(cx).harness_contact_target(group, window, cx).0 {
            let _ = window.draw(cx);
            press_key("enter", window, cx);
            let activated = shell.read(cx).harness_contact_target(group, window, cx).1;
            println!(
                "UI_B3_CHECK contact_tab_group={group} tabs={count} enter_activated={activated}"
            );
            return activated;
        }
    }
    eprintln!("UI_B6_CONTACT_TAB group={group} target_unreachable");
    false
}

pub(super) fn verify(scenario: Scenario, window: &Window) -> Result<(), &'static str> {
    if base(scenario) == "b3-ai-main" && scenario.width == 480 {
        let positions = ["ai-keep", "ai-skip", "ai-trash"].map(target);
        let viewport = window.viewport_size();
        if !positions.into_iter().all(|position| {
            position.is_some_and(|point| {
                point.y > px(16.)
                    && point.y + px(17.) <= viewport.height
                    && point.x >= px(16.)
                    && point.x + px(16.) <= viewport.width
            })
        }) {
            return Err("AI 清理的三个逐封决策未全部进入 480×420 首屏");
        }
        println!("UI_B3_CHECK ai_decisions_in_first_viewport=true positions={positions:?}");
    }
    if base(scenario) == "b3-unsubscribe-main" && scenario.width == 480 {
        let action = target("b3-unsub-first-action").ok_or("首条退订候选未显示操作入口")?;
        if action.y + px(17.) > window.viewport_size().height {
            return Err("首条退订候选的操作入口在首屏之外");
        }
        println!("UI_B3_CHECK unsubscribe_candidate_in_first_viewport=true position={action:?}");
    }
    if base(scenario) == "b3-activity-empty" && scenario.width == 480 {
        let action = target("b3-activity-empty-action").ok_or("邮件活动空态未显示刷新入口")?;
        if action.y + px(17.) > window.viewport_size().height {
            return Err("邮件活动空态的刷新入口在首屏之外");
        }
        println!("UI_B3_CHECK activity_empty_in_first_viewport=true position={action:?}");
    }
    Ok(())
}
