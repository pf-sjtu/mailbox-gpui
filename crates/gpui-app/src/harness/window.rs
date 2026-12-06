//! 运行真实 Shell，拦截来自桌面的操作，只允许夹具所需的本地输入。

use super::{CONTRACT_EXIT, Scenario, View, find::exercise_find, fixtures, polish, rows};
use crate::{
    actions::Command,
    i18n::I18n,
    state::{MailScope, actions_bridge::ServiceContext},
    theme::ThemeMode,
    views::Shell,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, EntityInputHandler, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, PlatformInput, Point,
    Render, Styled, Window, WindowBounds, WindowOptions, canvas, div, point, px, size,
};
use mailbox_service::platform::{AppHost, HeadlessHostCallbacks};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    error::Error,
    io::{self, Write},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

thread_local! {
    static FIXTURE_CLICK: Cell<bool> = const { Cell::new(false) };
    static QUOTE_FOCUS: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };
    static CONTROL_TARGETS: RefCell<HashMap<&'static str, Point<Pixels>>> = RefCell::default();
}

/// 仅在开发采集构建中记录控件实际布局位置。
pub(crate) fn control_target(id: &'static str, control: impl IntoElement) -> gpui_kit::Div {
    div().relative().min_w_0().child(control).child(
        canvas(
            |_, _, _| (),
            move |bounds, (), _, _| {
                CONTROL_TARGETS.with_borrow_mut(|targets| {
                    targets.insert(id, bounds.center());
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}

pub(crate) fn record_quote_focus(focus: &FocusHandle) {
    QUOTE_FOCUS.with_borrow_mut(|target| *target = Some(focus.clone()));
}

pub(super) fn enable_fixture_input() {
    FIXTURE_CLICK.set(true);
}

fn focus_quote(window: &mut Window, cx: &mut App) -> bool {
    QUOTE_FOCUS.with_borrow(|focus| {
        focus.as_ref().is_some_and(|focus| {
            for _ in 0..128 {
                if focus.is_focused(window) {
                    return true;
                }
                window.focus_next(cx);
            }
            false
        })
    })
}

pub(super) fn target(id: &str) -> Option<Point<Pixels>> {
    CONTROL_TARGETS.with_borrow(|targets| targets.get(id).copied())
}

pub(super) fn take_target(id: &str) -> Option<Point<Pixels>> {
    CONTROL_TARGETS.with_borrow_mut(|targets| targets.remove(id))
}

struct CaptureRoot(Entity<Shell>);

impl Render for CaptureRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .capture_any_mouse_down(|_, _, cx| {
                if !FIXTURE_CLICK.get() {
                    cx.stop_propagation();
                }
            })
            .capture_any_mouse_up(|_, _, cx| {
                if !FIXTURE_CLICK.get() {
                    cx.stop_propagation();
                }
            })
            .capture_key_down(|_, _, cx| {
                if !FIXTURE_CLICK.get() {
                    cx.stop_propagation();
                }
            })
            .child(self.0.clone())
    }
}

pub(super) fn run(scenario: Scenario) -> Result<i32, Box<dyn Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    mailbox_service::platform::init_runtime(runtime.handle().clone());
    let host = AppHost::new(runtime.handle().clone(), Arc::new(HeadlessHostCallbacks));
    let service = ServiceContext::new(host, false);
    let outcome = Rc::new(Cell::new(1));
    let app_outcome = outcome.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            crate::actions::bind_shortcuts(cx);
            let bounds = Bounds::centered(
                None,
                size(
                    px(f32::from(scenario.width)),
                    px(f32::from(scenario.height)),
                ),
                cx,
            );
            let opened = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    focus: false,
                    ..WindowOptions::default()
                },
                cx,
                |window, cx| {
                    window.set_window_title("Mailbox");
                    let shell = cx.new(|cx| {
                        let mut shell = Shell::new(I18n::new(scenario.locale), service, window, cx);
                        if scenario.view == View::Compose {
                            shell.query.scope = MailScope::Folder(fixtures::DRAFTS.to_string());
                        }
                        shell
                    });
                    cx.new(|_| CaptureRoot(shell))
                },
            );
            match opened {
                Ok((handle, root)) => {
                    let shell = root.read(cx).0.clone();
                    if let View::Contract(contract) = scenario.view {
                        cx.spawn(async move |cx| {
                            let fixture =
                                crate::views::harness_contracts::Fixture::new(handle, shell, cx);
                            let result = fixture.exercise(contract, cx).await;
                            cx.update(|cx| match result {
                                Ok(()) => ready_signal(&app_outcome, cx),
                                Err(error) => {
                                    eprintln!("UI_ERROR {} {error}", scenario.id);
                                    cx.quit();
                                }
                            });
                        })
                        .detach();
                    } else {
                        drive(handle, shell, scenario, app_outcome, cx);
                    }
                }
                Err(error) => {
                    eprintln!("UI_ERROR {error}");
                    cx.quit();
                }
            }
        });
    Ok(outcome.get())
}

#[allow(
    clippy::too_many_lines,
    reason = "测试夹具的加载、定位和捕获在一个状态循环内完成"
)]
fn drive(
    handle: AnyWindowHandle,
    shell: Entity<Shell>,
    scenario: Scenario,
    outcome: Rc<Cell<i32>>,
    cx: &mut App,
) {
    let timer = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let start = Instant::now();
        let mut activated = false;
        let mut b2_stage = 0;
        let mut b4_stage = 0;
        let charset_fixture = scenario.id.starts_with("reader-charset");
        let extended_fixture = charset_fixture
            || scenario.id.starts_with("b4-")
            || scenario.id.starts_with("menu-")
            || matches!(
                scenario.id.trim_end_matches("-dark"),
                "agent-confirm"
                    | "compose"
                    | "empty-trash-confirm"
                    | "empty-trash-local"
                    | "outbox-menu"
            );
        let budget = Duration::from_secs(if extended_fixture {
            90
        } else if scenario.id.starts_with("b2-registry") {
            24
        } else {
            15
        });
        while start.elapsed() < budget {
            timer.timer(Duration::from_millis(40)).await;
            let ready = cx.update(|cx| {
                handle.update(cx, |_, window, cx| {
                    if activated {
                        if scenario.id.starts_with("b4-") {
                            let (stage, ready) =
                                super::b4::step(scenario, b4_stage, &shell, window, cx);
                            b4_stage = stage;
                            return ready;
                        }
                        if scenario.id.starts_with("b2-") {
                            let (stage, ready) =
                                super::b2::step(scenario, b2_stage, &shell, window, cx);
                            b2_stage = stage;
                            return ready;
                        }
                        if charset_fixture {
                            if scenario.id == "reader-charset-refetch" {
                                return shell.update(cx, |shell, cx| {
                                    let ready =
                                        shell.harness_show_charset_repair(fixtures::CHARSET_MAIL);
                                    if ready {
                                        cx.notify();
                                    }
                                    ready
                                });
                            }
                            return shell
                                .read(cx)
                                .harness_charset_mail_ready(fixtures::CHARSET_MAIL);
                        }
                        if scenario.id.trim_end_matches("-dark") == "agent-confirm" {
                            assert!(shell.read(cx).harness_confirmation_has_reject_focus(window));
                            press_key("j", window, cx);
                            assert!(shell.read(cx).harness_confirmation_has_reject_focus(window));
                            if scenario.width == 480 {
                                press_key("shift-tab", window, cx);
                                assert!(shell.read(cx).harness_agent_details_focused(window));
                                let _ = window.draw(cx);
                                press_key("end", window, cx);
                                assert!(shell.read(cx).harness_agent_details_at_end());
                                press_key("home", window, cx);
                                println!(
                                    "UI_B4_CHECK agent_tab_details=true agent_details_scrolled=true"
                                );
                            }
                            shell.update(cx, |shell, cx| {
                                shell.harness_focus_agent_action(true, window, cx);
                            });
                            press_key("enter", window, cx);
                            assert!(shell.read(cx).harness_confirmation_is_open());
                            shell.update(cx, |shell, cx| {
                                shell.harness_focus_agent_action(false, window, cx);
                            });
                        }

                        return !matches!(
                            scenario.view,
                            View::Compose | View::ComposeAccount | View::ComposeEmpty
                        ) || shell.read(cx).has_editor();
                    }
                    let current = shell.read(cx);
                    let expected_messages = if scenario.view == View::Compose {
                        1
                    } else if ["search-filtered", "search-legacy-sort"]
                        .iter()
                        .any(|name| scenario.id.starts_with(name))
                    {
                        80
                    } else {
                        60
                    };
                    let rows_ready = if charset_fixture {
                        let target = fixtures::CHARSET_MAIL.to_string();
                        current
                            .state
                            .messages
                            .iter()
                            .any(|row| row.message_id == target)
                    } else {
                        !current.list_pending && current.state.messages.len() == expected_messages
                    };
                    if current.locked || !rows_ready {
                        return false;
                    }
                    let draft = &current.state.messages[0];
                    let (account, draft_id) = (draft.account_id.clone(), draft.message_id.clone());
                    shell.update(cx, |shell, cx| {
                        match scenario.view {
                            View::List
                            | View::Hover
                            | View::StarredHover
                            | View::RowFocus
                            | View::RowOpen
                            | View::KeyboardInput
                            | View::Contract(_) => {}
                            View::Reader(id) => shell.open_mail_by_id(id.to_string(), window, cx),
                            View::Tooltip
                            | View::ReaderMore
                            | View::ReaderFind
                            | View::ReaderFindNext
                            | View::CategoryMore => {
                                shell.open_mail_by_id(fixtures::MARKETING.to_string(), window, cx);
                            }
                            View::QuoteKeyboard
                            | View::PlainQuoteService
                            | View::ReaderFindQuote
                            | View::ReaderFindQuoteExpand => {
                                shell.open_mail_by_id(fixtures::PLAIN_MAIL.to_string(), window, cx);
                            }
                            View::MinReaderFind => {
                                shell.open_mail_by_id(fixtures::REMOTE.to_string(), window, cx);
                            }
                            View::ReaderFindLine => {
                                shell.open_mail_by_id(fixtures::LONG_FIND.to_string(), window, cx);
                            }
                            View::Workspace(route) => shell.navigate(route, window, cx),
                            View::AccountMore => shell.navigate(
                                crate::views::WorkspaceRoute::Settings(
                                    crate::views::SettingsTab::Accounts,
                                ),
                                window,
                                cx,
                            ),
                            View::Compose => shell.resume_draft(account, &draft_id, window, cx),
                            View::ComposeAccount | View::ComposeEmpty => {
                                shell.new_mail(Command::ComposeNew, window, cx);
                            }
                        }
                        if scenario.id.trim_end_matches("-dark") == "agent-confirm" {
                            shell.show_harness_agent_confirmation(window, cx);
                        }
                        if scenario.id == "light-titlebar" {
                            shell.apply_appearance_from_settings(
                                None,
                                Some(ThemeMode::Light),
                                None,
                                None,
                                None,
                                window,
                                cx,
                            );
                        }
                        polish::prepare(scenario.id, shell);
                        super::audit::prepare(scenario, shell);
                    });
                    activated = true;
                    false
                })
            });
            if ready.unwrap_or(false) {
                // 等待本地任务池写回正文、摘要和工作区内容。
                timer.timer(Duration::from_millis(800)).await;
                let positioned = cx
                    .update(|cx| {
                        handle.update(cx, |_, window, cx| {
                            if scenario.view == View::QuoteKeyboard && !focus_quote(window, cx) {
                                return false;
                            }
                            if scenario.view == View::PlainQuoteService
                                && !QUOTE_FOCUS.with_borrow(Option::is_some)
                            {
                                return false;
                            }
                            let pointer = match scenario.view {
                                View::Tooltip => target("reader-find"),
                                View::ReaderMore => target("reader-more"),
                                View::CategoryMore => target("category-more"),
                                View::AccountMore => target("account-more"),
                                View::ComposeAccount => {
                                    if let Some(position) = target("compose-account") {
                                        Some(position)
                                    } else {
                                        if let Some(position) = target("compose-sender-fields") {
                                            point_at(window, cx, position, true);
                                        }
                                        return false;
                                    }
                                }
                                View::Hover => rows::position(fixtures::MARKETING),
                                View::StarredHover => rows::position(fixtures::PLAIN_MAIL),
                                View::RowFocus | View::RowOpen
                                    if !rows::focus_first(window, cx) =>
                                {
                                    return false;
                                }
                                _ => Some(point(px(-1.), px(-1.))),
                            };
                            let term = match scenario.view {
                                View::ReaderFind | View::ReaderFindNext | View::MinReaderFind => {
                                    Some("the")
                                }
                                View::ReaderFindLine => Some("waypoint"),
                                View::ReaderFindQuote | View::ReaderFindQuoteExpand => {
                                    Some("proof")
                                }
                                _ => None,
                            };
                            if let Some(term) = term {
                                shell.update(cx, |shell, cx| {
                                    shell.show_reader_find(window, cx);
                                    shell
                                        .find
                                        .update(cx, |find, cx| find.set_value(term, window, cx));
                                    cx.notify();
                                });
                            }
                            let Some(pointer) = pointer else {
                                return false;
                            };
                            point_at(
                                window,
                                cx,
                                pointer,
                                matches!(
                                    scenario.view,
                                    View::ReaderMore
                                        | View::ComposeAccount
                                        | View::CategoryMore
                                        | View::AccountMore
                                ),
                            );
                            true
                        })
                    })
                    .unwrap_or(false);
                if !positioned {
                    continue;
                }
                let mut interaction_succeeded = true;
                if polish::scene(scenario.id).is_some() {
                    interaction_succeeded = cx.update(|cx| {
                        handle
                            .update(cx, |_, window, cx| {
                                FIXTURE_CLICK.set(true);
                                let succeeded = polish::exercise(scenario.id, &shell, window, cx);
                                FIXTURE_CLICK.set(false);
                                succeeded
                                    && super::b4::verify_legacy_menu(scenario.id, shell.read(cx))
                            })
                            .unwrap_or(false)
                    });
                } else if scenario.view == View::ReaderFindNext {
                    timer.timer(Duration::from_millis(150)).await;
                    interaction_succeeded = cx.update(|cx| {
                        handle
                            .update(cx, |_, w, cx| {
                                target("find-next").is_some_and(|position| {
                                    point_at(w, cx, position, true);
                                    true
                                })
                            })
                            .unwrap_or(false)
                    });
                } else if scenario.view == View::ReaderFindQuoteExpand {
                    timer.timer(Duration::from_millis(150)).await;
                    interaction_succeeded = cx.update(|cx| {
                        handle
                            .update(cx, |_, w, cx| {
                                target("find-expand-quotes").is_some_and(|position| {
                                    point_at(w, cx, position, true);
                                    true
                                })
                            })
                            .unwrap_or(false)
                    });
                    timer.timer(Duration::from_millis(150)).await;
                    interaction_succeeded &= target("quote-expanded").is_some()
                        && cx.update(|cx| shell.read(cx).harness_reader_matches()) == (1, 4);
                } else if scenario.view == View::QuoteKeyboard {
                    timer.timer(Duration::from_millis(150)).await;
                    cx.update(|cx| {
                        let _ = handle.update(cx, |_, w, cx| press_key("enter", w, cx));
                    });
                    timer.timer(Duration::from_millis(150)).await;
                    interaction_succeeded = target("quote-expanded").is_some();
                } else if scenario.view == View::RowFocus {
                    interaction_succeeded = rows::exercise(handle, &shell, &timer, cx).await;
                } else if scenario.view == View::RowOpen {
                    interaction_succeeded = rows::open(handle, &shell, &timer, cx).await;
                } else if scenario.view == View::KeyboardInput {
                    interaction_succeeded = cx.update(|cx| {
                        handle
                            .update(cx, |_, w, cx| exercise_shortcut_focus(&shell, w, cx))
                            .unwrap_or(false)
                    });
                } else if scenario.view == View::ReaderFindLine {
                    interaction_succeeded = exercise_find(handle, &shell, &timer, cx).await;
                } else if scenario.id == "starred-hover-tooltip" {
                    timer.timer(Duration::from_millis(150)).await;
                    interaction_succeeded = cx.update(|cx| {
                        handle
                            .update(cx, |_, w, cx| {
                                target("hover-remove-star").is_some_and(|point| {
                                    point_at(w, cx, point, false);
                                    true
                                })
                            })
                            .unwrap_or(false)
                    });
                }
                if !interaction_succeeded {
                    cx.update(|cx| {
                        eprintln!("UI_ERROR {} 未到达预期交互状态", scenario.id);
                        cx.quit();
                    });
                    return;
                }
                if scenario.id.starts_with("menu-row-mark-five")
                    || scenario.id.starts_with("menu-row-outside")
                {
                    let mut verified = false;
                    for _ in 0..30 {
                        if polish::verify_marked_messages() {
                            verified = true;
                            break;
                        }
                        timer.timer(Duration::from_millis(100)).await;
                    }
                    if !verified {
                        cx.update(|cx| {
                            eprintln!("UI_ERROR {} SQLite 未读回所选邮件的已读状态", scenario.id);
                            cx.quit();
                        });
                        return;
                    }
                }
                if scenario.id == "drag-messages-commit" {
                    let mut moved = false;
                    for _ in 0..30 {
                        timer.timer(Duration::from_millis(100)).await;
                        moved = cx
                            .update(|cx| polish::committed_messages_are_in_target(shell.read(cx)));
                        if moved {
                            break;
                        }
                    }
                    if !moved {
                        cx.update(|cx| {
                            eprintln!("UI_ERROR drag-messages-commit 未在目标文件夹读回两封邮件");
                            cx.quit();
                        });
                        return;
                    }
                }
                if matches!(
                    scenario.id,
                    "drag-messages-rejected" | "drag-messages-unknown"
                ) {
                    let show_unknown = scenario.id.ends_with("-unknown");
                    let mut delivered = false;
                    let mut visible = false;
                    for _ in 0..30 {
                        timer.timer(Duration::from_millis(100)).await;
                        visible = cx.update(|cx| {
                            if !delivered
                                && let Some(events) =
                                    polish::settle_fixture_moves(shell.read(cx), show_unknown)
                            {
                                delivered = handle
                                    .update(cx, |_, window, cx| {
                                        shell.update(cx, |this, cx| {
                                            for event in events {
                                                this.receive(Some(event), window, cx);
                                            }
                                        });
                                    })
                                    .is_ok();
                            }
                            delivered
                                && polish::move_result_is_visible(shell.read(cx), show_unknown)
                        });
                        if visible {
                            break;
                        }
                    }
                    if !visible {
                        cx.update(|cx| {
                            eprintln!(
                                "UI_POLISH_MOVE delivered={delivered}, {}",
                                polish::move_fixture_diagnostic(shell.read(cx))
                            );
                            eprintln!("UI_ERROR {} 未读回恢复的邮件或远端结果", scenario.id);
                            cx.quit();
                        });
                        return;
                    }
                }
                if scenario.id.starts_with("empty-trash") {
                    let denied = scenario.id.starts_with("empty-trash-denied");
                    let local = scenario.id.starts_with("empty-trash-local");
                    let partial = scenario.id.contains("partial");
                    let mut confirmed = false;
                    let mut ready = false;
                    for _ in 0..30 {
                        timer.timer(Duration::from_millis(100)).await;
                        ready = cx.update(|cx| {
                            if local {
                                if shell.read(cx).harness_empty_local_count() == Some(3) {
                                    println!("UI_B4_CHECK empty_local_count=3");
                                    return true;
                                }
                                return false;
                            }
                            if shell.read(cx).harness_empty_confirmation() {
                                if scenario.id.starts_with("empty-trash-known") {
                                    let ready = shell.update(cx, |shell, cx| {
                                        shell.harness_confirm_remote_count(cx)
                                    });
                                    if ready {
                                        println!("UI_B4_CHECK empty_remote_count_display=3");
                                    }
                                    return ready;
                                }
                                if partial {
                                    return handle
                                        .update(cx, |_, window, cx| {
                                            polish::show_partial_empty(
                                                &shell,
                                                window,
                                                cx,
                                                scenario.id.ends_with("details"),
                                            )
                                        })
                                        .unwrap_or(false);
                                }
                                if !denied {
                                    return true;
                                }
                                if !confirmed {
                                    confirmed = handle
                                        .update(cx, |_, window, cx| {
                                            polish::confirm_empty(window, cx)
                                        })
                                        .unwrap_or(false);
                                }
                            }
                            confirmed
                                && shell.read(cx).harness_feedback().is_some_and(|text| {
                                    text.starts_with("暂时无法清空文件夹")
                                        || text.starts_with("Could not empty folder")
                                })
                        });
                        if ready {
                            break;
                        }
                    }
                    if !ready {
                        cx.update(|cx| {
                            eprintln!(
                                "UI_ERROR {} missing empty-folder confirmation or denial",
                                scenario.id
                            );
                            cx.quit();
                        });
                        return;
                    }
                }
                if [
                    "search-sorted",
                    "search-diagnostic",
                    "search-filtered",
                    "search-legacy-sort",
                ]
                .iter()
                .any(|name| scenario.id.starts_with(name))
                {
                    let mut ready = false;
                    let mut filtered = false;
                    for _ in 0..30 {
                        timer.timer(Duration::from_millis(100)).await;
                        ready = cx.update(|cx| {
                            if scenario.id.starts_with("search-filtered") {
                                if !filtered && shell.read(cx).harness_boundary_unfiltered_ready() {
                                    filtered = handle
                                        .update(cx, |_, window, cx| {
                                            polish::select_boundary_filter(window, cx)
                                        })
                                        .unwrap_or(false);
                                }
                                filtered
                                    && shell.read(cx).harness_filter_boundary_ready(
                                        &fixtures::SEARCH_BOUNDARY.to_string(),
                                    )
                            } else if scenario.id.starts_with("search-legacy-sort") {
                                shell.read(cx).harness_legacy_search_ready()
                            } else {
                                shell.read(cx).harness_sorted_search_ready()
                            }
                        });
                        if ready {
                            break;
                        }
                    }
                    if ready && scenario.id.starts_with("search-sorted") {
                        ready = cx.update(|cx| {
                            handle
                                .update(cx, |_, window, cx| {
                                    polish::verify_search_sort(&shell, window, cx)
                                })
                                .unwrap_or(false)
                        });
                    }
                    if !ready {
                        cx.update(|cx| {
                            eprintln!(
                                "UI_ERROR {} search count or date order missing",
                                scenario.id
                            );
                            cx.quit();
                        });
                        return;
                    }
                }
                if scenario.view == View::Tooltip || scenario.id == "starred-hover-tooltip" {
                    timer.timer(Duration::from_millis(750)).await;
                }
                if scenario.id.starts_with("b3-") {
                    let staged = cx.update(|cx| {
                        handle
                            .update(cx, |_, window, cx| {
                                super::b3::stage(scenario, &shell, window, cx)
                            })
                            .unwrap_or(false)
                    });
                    if !staged {
                        continue;
                    }
                    let _ = cx.update(|cx| {
                        handle.update(cx, |_, window, _| {
                            window.on_next_frame(move |window, _| {
                                window.on_next_frame(move |window, cx| {
                                    if let Err(error) = super::b3::verify(scenario, window) {
                                        eprintln!("UI_ERROR {} {error}", scenario.id);
                                        cx.quit();
                                        return;
                                    }
                                    ready_signal(&outcome, cx);
                                });
                            });
                        })
                    });
                    return;
                }
                if scenario.id.starts_with("b1-") {
                    let _ = cx.update(|cx| {
                        handle.update(cx, |_, window, cx| {
                            if let Err(error) = super::b1::verify(scenario, &shell, window, cx) {
                                eprintln!("UI_ERROR {} {error}", scenario.id);
                                cx.quit();
                                return;
                            }
                            window.on_next_frame(move |_, cx| ready_signal(&outcome, cx));
                        })
                    });
                    return;
                }
                let _ = cx.update(|cx| {
                    handle.update(cx, |_, window, _| {
                        window.on_next_frame(move |window, _| {
                            window.on_next_frame(move |window, cx| {
                                if scenario_matches(
                                    shell.read(cx),
                                    super::b4::capture_scenario(scenario),
                                ) {
                                    if super::audit::stage(scenario, &shell, window, cx) {
                                        window.on_next_frame(move |window, _| {
                                            window.on_next_frame(move |_, cx| {
                                                ready_signal(&outcome, cx);
                                            });
                                        });
                                    } else {
                                        ready_signal(&outcome, cx);
                                    }
                                } else {
                                    eprintln!("UI_ERROR {} 未保持预期工作区", scenario.id);
                                    cx.quit();
                                }
                            });
                        });
                    })
                });
                return;
            }
        }
        cx.update(|cx| {
            let current = shell.read(cx);
            if charset_fixture {
                let checks = current.harness_charset_mail_checks(fixtures::CHARSET_MAIL);
                eprintln!(
                    "UI_CHARSET_CHECKS selected/decoded/inline/attachment/preview {checks:?}"
                );
            }
            eprintln!(
                "UI_ERROR {} 未加载预期视图，账户 {}，邮件 {}，编辑器 {}，列表错误 {:?}",
                scenario.id,
                current.state.accounts.len(),
                current.state.messages.len(),
                current.has_editor(),
                current.list_error,
            );
            cx.quit();
        });
    })
    .detach();
}

fn exercise_shortcut_focus(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let input = shell.read(cx).search.clone();
    input.read(cx).focus_handle(cx).focus(window, cx);
    let _ = window.draw(cx);
    press_key("c", window, cx);
    if shell.read(cx).has_editor() {
        return false;
    }
    let marked = input.update(cx, |input, cx| {
        input.replace_and_mark_text_in_range(None, "邮件", Some(2..2), window, cx);
        input.marked_text_range(window, cx)
    });
    let _ = window.draw(cx);
    press_key("c", window, cx);
    if marked != Some(0..2)
        || shell.read(cx).has_editor()
        || input.update(cx, |input, cx| input.marked_text_range(window, cx)) != marked
    {
        return false;
    }
    input.update(cx, |input, cx| input.unmark_text(window, cx));
    shell.read(cx).focus.clone().focus(window, cx);
    let _ = window.draw(cx);
    press_key("c", window, cx);
    shell.read(cx).has_editor()
}

fn scenario_matches(shell: &Shell, scenario: Scenario) -> bool {
    if shell.locked || shell.state.accounts.len() != 5 || shell.list_error.is_some() {
        return false;
    }
    match scenario.view {
        View::Workspace(route) => {
            use crate::views::{SettingsTab, WorkspaceRoute};
            let route = super::b2::final_route(scenario.id).unwrap_or(match route {
                WorkspaceRoute::Settings(SettingsTab::Stats) => WorkspaceRoute::MailActivity,
                WorkspaceRoute::Settings(SettingsTab::Unsubscribe) => WorkspaceRoute::Unsubscribe,
                route => route,
            });
            shell.route == route
        }
        View::Reader(id) if scenario.id == "reader-charset-refetch" => {
            shell.harness_loaded_mail(id)
        }
        View::Reader(id) if id == fixtures::CHARSET_MAIL => shell.harness_charset_mail_ready(id),
        View::Reader(id) => shell.harness_loaded_mail(id),
        View::AccountMore => {
            shell.route
                == crate::views::WorkspaceRoute::Settings(crate::views::SettingsTab::Accounts)
        }
        View::Compose | View::ComposeAccount | View::ComposeEmpty | View::KeyboardInput => {
            shell.has_editor()
        }
        _ => shell.route == crate::views::WorkspaceRoute::Mail,
    }
}

pub(super) fn point_at(
    window: &mut Window,
    cx: &mut App,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    click: bool,
) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..MouseMoveEvent::default()
        }),
        cx,
    );
    if click {
        FIXTURE_CLICK.set(true);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..MouseDownEvent::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..MouseUpEvent::default()
            }),
            cx,
        );
        FIXTURE_CLICK.set(false);
    }
}

pub(super) fn press_key(key: &'static str, window: &mut Window, cx: &mut App) {
    let keystroke = Keystroke::parse(key).expect("采集键位有效");
    FIXTURE_CLICK.set(true);
    window.dispatch_event(
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }),
        cx,
    );
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    FIXTURE_CLICK.set(false);
}

fn ready_signal(outcome: &Cell<i32>, cx: &mut App) {
    let memory_secret_operations = mailbox_service::ui_harness::AppSecretStore::operation_count();
    let network_denied = mailbox_service::network_policy::require_network_access().is_err();
    if memory_secret_operations == 0 || !network_denied {
        eprintln!("UI_ERROR 采集隔离断言失败");
        cx.quit();
        return;
    }
    let evidence = serde_json::json!({
        "isolated_profile": true,
        "credential_backend": "memory",
        "memory_secret_operations": memory_secret_operations,
        "network_denied": network_denied,
    });
    let mut stdout = io::stdout().lock();
    if writeln!(stdout, "UI_ISOLATION {evidence}")
        .and_then(|()| writeln!(stdout, "UI_READY"))
        .and_then(|()| stdout.flush())
        .is_ok()
    {
        outcome.set(0);
        // 合约测试正常退出，使 LLVM 保存子进程的覆盖率计数。
        if std::env::var_os(CONTRACT_EXIT).is_some() {
            cx.quit();
        }
        super::audit::schedule_exit(cx);
    } else {
        cx.quit();
    }
}
