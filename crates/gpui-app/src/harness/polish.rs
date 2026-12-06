//! 用隔离窗口内的事件验证菜单、选择、拖动与密度。
use super::{View, fixtures, rows, window::press_key};
use crate::views::{Pane, Shell};
use gpui_kit::{
    App, Bounds, Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, Window, point, px,
};
use std::{cell::RefCell, collections::HashMap};

mod checks;
mod input;
pub(super) use checks::verify_marked_messages;
mod replay;
mod sort;
pub(super) use replay::{move_fixture_diagnostic, move_result_is_visible, settle_fixture_moves};
pub(super) use sort::verify_search_sort;

thread_local! {
    static TARGETS: RefCell<HashMap<String, Bounds<Pixels>>> = RefCell::default();
}

pub(crate) fn record_target(id: String, bounds: Bounds<Pixels>) {
    TARGETS.with_borrow_mut(|targets| {
        targets.insert(id, bounds);
    });
}

pub(crate) fn measure_target(id: &'static str) -> impl gpui_kit::IntoElement {
    use gpui_kit::Styled as _;

    gpui_kit::canvas(
        |_, _, _| (),
        move |bounds, (), _, _| record_target(id.to_owned(), bounds),
    )
    .absolute()
    .inset_0()
}

pub(super) fn target(id: &str) -> Option<Bounds<Pixels>> {
    TARGETS.with_borrow(|targets| targets.get(id).copied())
}

#[allow(clippy::too_many_lines, reason = "采集标识和对应视图在同一处登记")]
pub(super) fn scene(id: &str) -> Option<(&'static str, View)> {
    const SCENES: &[(&str, &str)] = &[
        ("outbox-sorted", "outbox-sorted-dark"),
        ("outbox-filter", "outbox-filter-dark"),
        ("outbox-menu", "outbox-menu-dark"),
        ("outbox-detail", "outbox-detail-dark"),
        ("outbox-480", "outbox-480-dark"),
        ("sort-menu", "sort-menu-dark"),
        ("sort-control", "sort-control-dark"),
        ("sort-control-480", "sort-control-480-dark"),
        ("search-sorted-480", "search-sorted-480-dark"),
        ("search-sorted", "search-sorted-dark"),
        ("search-filtered", "search-filtered-dark"),
        ("search-legacy-sort", "search-legacy-sort-dark"),
        ("search-help", "search-help-dark"),
        ("search-help-480", "search-help-480-dark"),
        ("search-advanced", "search-advanced-dark"),
        (
            "search-positions-incomplete",
            "search-positions-incomplete-dark",
        ),
        ("search-diagnostic", "search-diagnostic-dark"),
        ("menu-empty-unconfirmed", "menu-empty-unconfirmed-dark"),
        ("empty-role-confirm", "empty-role-confirm-dark"),
        ("move-four-batches", "move-four-batches-dark"),
        ("dot-hierarchy", "dot-hierarchy-dark"),
        ("drag-hierarchy-missing", "drag-hierarchy-missing-dark"),
        ("drag-hierarchy-mismatch", "drag-hierarchy-mismatch-dark"),
        ("quick-filters-480", "quick-filters-480-dark"),
        ("quick-filters-1024", "quick-filters-1024-dark"),
        ("quick-filters-1440", "quick-filters-1440-dark"),
        ("quick-filters-narrow", "quick-filters-narrow-dark"),
        ("list-empty-snippet", "list-empty-snippet-dark"),
        ("menu-row", "menu-row-dark"),
        ("menu-row-multi", "menu-row-multi-dark"),
        ("menu-row-cross-account", "menu-row-cross-account-dark"),
        ("b6-batch-menu", "b6-batch-menu-dark"),
        ("b6-batch-palette", "b6-batch-palette-dark"),
        ("menu-folder", "menu-folder-dark"),
        ("menu-reader", "menu-reader-dark"),
        ("reader-selection", "reader-selection-dark"),
        ("drag-messages", "drag-messages-dark"),
        ("drag-folder-deny", "drag-folder-deny-dark"),
        ("drag-folder-deny-release", "drag-folder-deny-release-dark"),
        ("drag-account-order", "drag-account-order-dark"),
        ("drag-folder-order", "drag-folder-order-dark"),
        ("menu-row-edge", "menu-row-edge-dark"),
        ("menu-row-edge-last", "menu-row-edge-last-dark"),
        ("menu-row-mark-five", "menu-row-mark-five-dark"),
        ("menu-row-outside", "menu-row-outside-dark"),
        ("menu-reader-link", "menu-reader-link-dark"),
        ("menu-reader-address", "menu-reader-address-dark"),
        ("menu-attachment", "menu-attachment-dark"),
        ("reader-copy-remote", "reader-copy-remote-dark"),
        ("reader-selection-short", "reader-selection-short-dark"),
        ("reader-compact-480", "reader-compact-480-dark"),
        ("reader-compact-1024", "reader-compact-1024-dark"),
        ("reader-input-shortcuts", "reader-input-shortcuts-dark"),
        ("compose-input-shortcuts", "compose-input-shortcuts-dark"),
        ("menu-trash", "menu-trash-dark"),
        ("menu-ordinary-trash", "menu-ordinary-trash-dark"),
        ("menu-ordinary-junk", "menu-ordinary-junk-dark"),
        ("empty-trash-confirm", "empty-trash-confirm-dark"),
        ("empty-trash-known", "empty-trash-known-dark"),
        ("empty-trash-local", "empty-trash-local-dark"),
        ("empty-trash-denied", "empty-trash-denied-dark"),
        ("empty-trash-partial", "en-US-empty-trash-partial-details"),
        (
            "reader-compact-480-attachments",
            "reader-compact-480-attachments-dark",
        ),
        (
            "list-empty-snippet-single",
            "list-empty-snippet-single-dark",
        ),
    ];
    match id {
        "drag-messages-commit" => return Some(("drag-messages-commit", View::List)),
        "drag-messages-rejected" => return Some(("drag-messages-rejected", View::List)),
        "drag-messages-unknown" => return Some(("drag-messages-unknown", View::List)),
        _ => {}
    }
    SCENES
        .iter()
        .flat_map(|&(light, dark)| [light, dark])
        .find(|name| *name == id)
        .map(|name| {
            (
                name,
                if name.starts_with("compose-input-shortcuts") {
                    View::Compose
                } else if name.starts_with("menu-reader-link") {
                    View::Reader(fixtures::MARKETING)
                } else if name.starts_with("reader-copy-remote")
                    || name.starts_with("reader-compact")
                {
                    View::Reader(fixtures::REMOTE)
                } else if name.starts_with("menu-attachment") {
                    View::Reader(fixtures::ATTACHMENT_MAIL)
                } else if name.starts_with("reader-selection")
                    || name.starts_with("menu-reader")
                    || name.starts_with("reader-input")
                {
                    View::Reader(fixtures::PLAIN_MAIL)
                } else {
                    View::List
                },
            )
        })
}

pub(super) fn prepare(id: &str, shell: &mut Shell) {
    if id.starts_with("quick-filters-480") {
        shell.layout.narrow = Pane::Sidebar;
    }
    if id.starts_with("quick-filters-narrow") {
        shell.layout.resize(Pane::Sidebar, 200.);
    }
    if id.starts_with("list-empty-snippet-single") {
        shell.query.scope = crate::state::MailScope::Folder(fixtures::INBOX.to_string());
    }
    if matches!(id, "drag-messages-rejected" | "drag-messages-unknown") {
        shell.query.scope = crate::state::MailScope::Folder(fixtures::INBOX.to_string());
        shell.state.checked.insert(fixtures::REMOTE.to_string());
    }
    if id.starts_with("menu-row-multi") || id.starts_with("drag-messages") {
        shell.state.checked.extend([
            fixtures::MARKETING.to_string(),
            fixtures::PLAIN_MAIL.to_string(),
        ]);
    }
    if id.starts_with("menu-row-cross-account") || id.starts_with("b6-batch-") {
        shell.state.checked.extend([
            fixtures::MARKETING.to_string(),
            fixtures::OTHER_ACCOUNT_MAIL.to_string(),
        ]);
    }
}

pub(super) fn show_partial_empty(
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
    open_details: bool,
) -> bool {
    shell.update(cx, |this, cx| {
        this.close_palette(window, cx);
        this.present_empty_outcome(
            fixtures::TRASH.to_string(),
            "Northwind / Trash",
            Ok(
                mailbox_service::message::EmptyFolderOutcome::MarkedDeleted {
                    detail: format!(
                        "EXPUNGE rejected. {}",
                        "The fixture server denied permission to expunge the current mailbox. "
                            .repeat(22)
                    ),
                    sync_error: None,
                },
            ),
            window,
            cx,
        );
    });
    if !open_details {
        return shell
            .read(cx)
            .harness_feedback()
            .is_some_and(|message| message.contains("已在服务器上标记删除"));
    }
    let _ = window.draw(cx);
    super::window::target("action-failures").is_some_and(|position| {
        click(position, MouseButton::Left, window, cx);
        let opened = shell.read(cx).harness_operation_details_visible();
        let _ = window.draw(cx);
        press_key("end", window, cx);
        let bottom = shell.read(cx).harness_detail_at_bottom();
        press_key("home", window, cx);
        opened && bottom
    })
}

#[allow(clippy::too_many_lines, reason = "验证场景按实际交互入口分派")]
pub(super) fn exercise(id: &str, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let id = id.trim_end_matches("-dark");
    let _ = window.draw(cx);
    match id {
        "outbox-sorted" | "outbox-filter" | "outbox-menu" | "outbox-detail" | "outbox-480" => {
            shell.update(cx, Shell::harness_prepare_outbox);
            let _ = window.draw(cx);
            match id {
                "outbox-sorted" => target("mail-list-sort").is_some_and(|bounds| {
                    click(bounds.center(), MouseButton::Left, window, cx);
                    let _ = window.draw(cx);
                    press_key("down", window, cx);
                    press_key("down", window, cx);
                    press_key("enter", window, cx);
                    shell.read(cx).harness_outbox_sorted()
                }),
                "outbox-filter" => {
                    super::window::target("outbox.filterVerification").is_some_and(|position| {
                        click(position, MouseButton::Left, window, cx);
                        shell.read(cx).harness_outbox_filtered()
                    })
                }
                "outbox-menu" => target("outbox-row-verify").is_some_and(|bounds| {
                    click(bounds.center(), MouseButton::Right, window, cx);
                    shell.read(cx).harness_outbox_selected()
                        && shell.read(cx).harness_outbox_menu_localized()
                }),
                "outbox-detail" => target("outbox-row-verify").is_some_and(|bounds| {
                    click(bounds.center(), MouseButton::Left, window, cx);
                    shell.read(cx).harness_outbox_selected()
                }),
                _ => target("outbox-row-verify").is_some(),
            }
        }
        "search-help" | "search-help-480" => {
            for _ in 0..48 {
                if shell.read(cx).harness_search_help_button_focused(window) {
                    break;
                }
                press_key("tab", window, cx);
            }
            let reached = shell.read(cx).harness_search_help_button_focused(window);
            press_key("enter", window, cx);
            let _ = window.draw(cx);
            let opened = shell.read(cx).harness_search_help_focused(window);
            press_key("escape", window, cx);
            let _ = window.draw(cx);
            let restored = shell.read(cx).harness_search_help_button_focused(window);
            press_key("enter", window, cx);
            reached && opened && restored && shell.read(cx).harness_search_help_focused(window)
        }
        "dot-hierarchy" => {
            let folder = fixtures::DOT_CHILD.to_string();
            let visible = target(&format!("folder-{folder}")).is_some();
            visible
                && shell.read(cx).state.folders.values().flatten().any(|row| {
                    row.folder_id == folder
                        && row.path == "Projects.Review"
                        && row.parent_id.is_some()
                        && row.imap_delimiter == Some('.')
                })
                && shell.read(cx).state.folders.values().flatten().any(|row| {
                    row.folder_id == fixtures::LITERAL_DOT_PEER.to_string()
                        && row.path == "Reports.2024"
                        && row.parent_id.is_none()
                        && row.imap_delimiter == Some('/')
                })
        }
        "sort-menu" | "sort-control" | "sort-control-480" => {
            sort::verify_list_sort(id, shell, window, cx)
        }
        "search-sorted"
        | "search-sorted-480"
        | "search-filtered"
        | "search-legacy-sort"
        | "search-advanced"
        | "search-diagnostic"
        | "search-positions-incomplete" => {
            let ok = shell.update(cx, |this, cx| this.harness_search_scene(id, window, cx));
            let _ = window.draw(cx);
            ok && (id != "search-advanced" || input::advanced_scroll(shell, window, cx))
        }
        "move-four-batches" => {
            let configured = shell.update(cx, |this, cx| this.harness_search_scene(id, window, cx));
            let _ = window.draw(cx);
            configured
                && super::window::target("older-move-batches").is_some_and(|position| {
                    click(position, MouseButton::Left, window, cx);
                    let _ = window.draw(cx);
                    shell.read(cx).harness_move_expanded()
                        && super::window::target("older-move-batches")
                            .is_some_and(|button| button.y < window.viewport_size().height)
                })
        }
        "menu-empty-unconfirmed" | "empty-role-confirm" => {
            target(&format!("folder-{}", fixtures::UNCONFIRMED_TRASH)).is_some_and(|bounds| {
                click(bounds.center(), MouseButton::Right, window, cx);
                let valid = shell
                    .read(cx)
                    .harness_menu_signature()
                    .is_some_and(|(_, items)| {
                        items.len() == 7 && items[3].1 && items[4].1 && !items[6].1
                    });
                if id == "empty-role-confirm" && valid {
                    for _ in 0..3 {
                        press_key("down", window, cx);
                    }
                    press_key("enter", window, cx);
                    return shell.read(cx).harness_empty_role_confirmation();
                }
                valid
            })
        }
        "menu-row" | "menu-row-multi" | "menu-row-cross-account" => row_menu(id, shell, window, cx),
        "b6-batch-menu" => {
            let Some(position) = super::window::target("batch-more") else {
                return false;
            };
            click(position, MouseButton::Left, window, cx);
            shell.update(cx, |this, cx| this.harness_batch_matches_mail_actions(cx))
        }
        "b6-batch-palette" => {
            press_key("ctrl-k", window, cx);
            shell.update(cx, |this, cx| {
                this.harness_b4_palette_query("移动", window, cx);
                this.harness_b4_show_disabled(cx);
                this.harness_batch_palette_move_disabled(cx)
            })
        }
        "menu-row-edge" | "menu-row-edge-last" => {
            checks::edge_menu(id.ends_with("-last"), shell, window, cx)
        }
        "menu-row-mark-five" | "menu-row-outside" => checks::mark_read(id, shell, window, cx),
        "menu-reader-link" => checks::copy_link(shell, window, cx),
        "menu-reader-address" => checks::copy_address(shell, window, cx),
        "menu-attachment" => target("reader-attachment").is_some_and(|bounds| {
            click(bounds.center(), MouseButton::Right, window, cx);
            shell
                .read(cx)
                .harness_menu_signature()
                .is_some_and(|(title, items)| {
                    title == "review.txt"
                        && items.len() == 3
                        && items.iter().all(|(_, enabled)| *enabled)
                })
        }),
        "reader-selection-short" => checks::compact_header(shell, window, cx),
        "reader-compact-480" | "reader-compact-1024" => checks::reader_occupancy(window),
        "reader-compact-480-attachments" => checks::jump_to_attachments(shell, window, cx),
        "en-US-empty-trash-partial-details" => show_partial_empty(shell, window, cx, true),
        "reader-input-shortcuts" => input::input_shortcuts(shell, window, cx),
        "compose-input-shortcuts" => input::compose_input_shortcuts(shell, window, cx),
        "reader-copy-remote" => checks::copy_remote_body(shell, window, cx),
        "drag-account-order" | "drag-folder-order" => checks::sorting_edge(id, shell, window, cx),
        "menu-folder" => folder_position(shell, "Inbox", window, cx).is_some_and(|position| {
            click(position, MouseButton::Right, window, cx);
            shell
                .read(cx)
                .harness_menu_signature()
                .is_some_and(|(_, items)| {
                    items.len() == 4 && items.iter().filter(|(_, enabled)| !*enabled).count() >= 2
                })
        }),
        "menu-trash" => folder_position(shell, "Trash", window, cx).is_some_and(|position| {
            click(position, MouseButton::Right, window, cx);
            shell
                .read(cx)
                .harness_menu_signature()
                .is_some_and(|(_, items)| {
                    items.len() == 5 && items.last().is_some_and(|(_, enabled)| *enabled)
                })
        }),
        "menu-ordinary-trash" | "menu-ordinary-junk" => {
            checks::ordinary_folder_menu(id, shell, window, cx)
        }
        "empty-trash-known" | "empty-trash-confirm" | "empty-trash-local" => {
            shell.update(cx, |shell, cx| {
                shell.layout.narrow = Pane::Sidebar;
                shell.harness_b4_open_empty_confirmation(fixtures::TRASH.to_string(), window, cx);
            });
            true
        }
        "empty-trash-denied" | "empty-trash-partial" => folder_position(shell, "Trash", window, cx)
            .is_some_and(|position| {
                click(position, MouseButton::Right, window, cx);
                press_key("up", window, cx);
                let selected = shell.read(cx).harness_menu_current();
                if !matches!(selected, Some(("清空…" | "Empty…", None))) {
                    eprintln!("UI_POLISH_EMPTY wrong menu item: {selected:?}");
                    return false;
                }
                press_key("enter", window, cx);
                true
            }),
        "menu-reader" | "reader-selection" => reader_selection(id, shell, window, cx),
        "drag-messages"
        | "drag-folder-deny"
        | "drag-folder-deny-release"
        | "drag-hierarchy-missing"
        | "drag-hierarchy-mismatch"
        | "drag-messages-commit"
        | "drag-messages-rejected"
        | "drag-messages-unknown" => exercise_drag(id, shell, window, cx),
        "list-empty-snippet" | "list-empty-snippet-single" => {
            let shell = shell.read(cx);
            shell
                .state
                .messages
                .iter()
                .all(|mail| mail.snippet.is_empty())
                && shell
                    .state
                    .messages
                    .iter()
                    .any(|mail| mail.first_attachment_name.as_deref() == Some("review.txt"))
                && (id != "list-empty-snippet-single"
                    || shell
                        .harness_message_preview(&fixtures::MARKETING.to_string())
                        .as_deref()
                        == Some(""))
        }
        _ => true,
    }
}

pub(super) fn select_boundary_filter(window: &mut Window, cx: &mut App) -> bool {
    let _ = window.draw(cx);
    target("search-starred").is_some_and(|button| {
        click(button.center(), MouseButton::Left, window, cx);
        true
    })
}

pub(super) fn confirm_empty(window: &mut Window, cx: &mut App) -> bool {
    super::window::target("confirm-overlay").is_some_and(|position| {
        click(position, MouseButton::Left, window, cx);
        true
    })
}

fn row_menu(id: &str, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(position) = rows::position(fixtures::MARKETING) else {
        return false;
    };
    if !rows::focus_first(window, cx) {
        return false;
    }
    press_key("shift-f10", window, cx);
    let keyboard = shell.read(cx).harness_menu_signature();
    let _ = window.draw(cx);
    press_key("escape", window, cx);
    super::window::enable_fixture_input();
    click(position, MouseButton::Right, window, cx);
    let pointer = shell.read(cx).harness_menu_signature();
    let _ = window.draw(cx);
    let initially_visible = id != "menu-row-cross-account"
        || pointer.as_ref().is_some_and(|(_, items)| {
            let Some(index) = items.iter().position(|(_, enabled)| *enabled) else {
                return false;
            };
            let visible = target("context-menu")
                .zip(target(&format!("context-item-{index}")))
                .is_some_and(|(menu, item)| {
                    item.top() >= menu.top() - px(1.) && item.bottom() <= menu.bottom() + px(1.)
                });
            let top_aligned = shell
                .read(cx)
                .harness_menu_viewport()
                .is_some_and(|viewport| {
                    (0..items.len()).all(|index| {
                        target(&format!("context-item-{index}")).is_some_and(|row| {
                            row.top() >= viewport.top() - px(1.)
                                || row.bottom() <= viewport.top() + px(1.)
                        })
                    })
                });
            println!("UI_B4_CHECK cross_account_initial_top_aligned={top_aligned}");
            if visible {
                println!("UI_B4_CHECK cross_account_initial_item_visible=true");
            } else {
                eprintln!(
                    "UI_B4_MENU_STATE index={index} menu={:?} item={:?}",
                    target("context-menu"),
                    target(&format!("context-item-{index}"))
                );
            }
            visible && top_aligned
        });
    initially_visible
        && keyboard == pointer
        && pointer.is_some_and(|(title, items)| {
            items.len() == 11
                && match id {
                    "menu-row-multi" => title.starts_with('2'),
                    "menu-row-cross-account" => {
                        title.starts_with('2')
                            && title.contains("Studio")
                            && title.contains("山岚设计")
                            && !items[7].1
                    }
                    _ => true,
                }
        })
}

fn reader_selection(id: &str, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(first) = target("reader-text-1") else {
        return false;
    };
    let start = point(first.left() + px(2.), first.center().y);
    click(start, MouseButton::Left, window, cx);
    let _ = window.draw(cx);
    if !shell.read(cx).harness_reader_body_focused(window) {
        return false;
    }
    shell.update(cx, |shell, _| shell.harness_clipboard_sentinel());
    press_key("ctrl-c", window, cx);
    if shell.read(cx).harness_reader_clipboard() != Some("clipboard sentinel") {
        return false;
    }
    if id == "reader-selection" {
        super::window::enable_fixture_input();
        let Some(second) = target("reader-text-2") else {
            return false;
        };
        let end = point(second.left() + px(140.), second.top() + px(8.));
        mouse_down(start, MouseButton::Left, window, cx);
        move_mouse(end, Some(MouseButton::Left), window, cx);
        let _ = window.draw(cx);
        mouse_up(end, MouseButton::Left, window, cx);
        let _ = window.draw(cx);
        if !shell.read(cx).harness_reader_body_focused(window) {
            return false;
        }
        press_key("ctrl-c", window, cx);
        return shell
            .read(cx)
            .harness_reader_clipboard()
            .is_some_and(|text| text.contains("team,") && text.contains('\n'));
    }
    press_key("ctrl-a", window, cx);
    press_key("ctrl-c", window, cx);
    let expected = shell.read(cx).harness_reader_clipboard();
    if !expected.is_some_and(|text| {
        text.starts_with("Hi team,") && text.contains('\n') && !text.contains("Hidden preheader")
    }) {
        return false;
    }
    super::window::enable_fixture_input();
    click(start, MouseButton::Right, window, cx);
    shell
        .read(cx)
        .harness_menu_signature()
        .is_some_and(|(_, items)| items.len() == 2 && items.iter().all(|(_, enabled)| *enabled))
}

fn folder_position(
    shell: &Entity<Shell>,
    name: &str,
    window: &Window,
    cx: &App,
) -> Option<Point<Pixels>> {
    shell
        .read(cx)
        .state
        .folders
        .values()
        .flatten()
        .filter(|folder| folder.name == name)
        .find_map(|folder| {
            target(&format!("folder-{}", folder.folder_id))
                .filter(|bounds| bounds.center().y < window.viewport_size().height)
                .map(|bounds| bounds.center())
        })
}

fn drag_positions(
    id: &str,
    commit: bool,
    shell: &Entity<Shell>,
    window: &Window,
    cx: &App,
) -> (Option<Point<Pixels>>, Option<Point<Pixels>>) {
    if commit {
        let folder = if id == "drag-messages-commit" {
            fixtures::LOCAL_DROP
        } else {
            fixtures::SERVER_DROP
        };
        (
            rows::position(fixtures::MARKETING),
            target(&format!("folder-{folder}")).map(|bounds| bounds.center()),
        )
    } else if id == "drag-messages" {
        (
            rows::position(fixtures::MARKETING),
            folder_position(shell, "Archive", window, cx),
        )
    } else if id.starts_with("drag-hierarchy") {
        (
            folder_position(shell, "Projects", window, cx),
            target(&format!("folder-{}", fixtures::LOCAL_DROP)).map(|bounds| bounds.center()),
        )
    } else {
        (
            folder_position(shell, "Projects", window, cx),
            folder_position(shell, "Projects", window, cx),
        )
    }
}

fn exercise_drag(id: &str, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let commit = matches!(
        id,
        "drag-messages-commit" | "drag-messages-rejected" | "drag-messages-unknown"
    );
    let (source, destination) = drag_positions(id, commit, shell, window, cx);
    let (Some(source), Some(destination)) = (source, destination) else {
        eprintln!("UI_POLISH_DRAG {id} missing source or target geometry");
        return false;
    };
    move_mouse(source, None, window, cx);
    let _ = window.draw(cx);
    mouse_down(source, MouseButton::Left, window, cx);
    move_mouse(
        point(source.x + px(16.), source.y),
        Some(MouseButton::Left),
        window,
        cx,
    );
    if !cx.has_active_drag() {
        eprintln!("UI_POLISH_DRAG {id} pointer movement did not start a drag");
        return false;
    }
    let before = checks::drag_storage_snapshot();
    press_key("escape", window, cx);
    if cx.has_active_drag() {
        eprintln!("UI_POLISH_DRAG {id} Escape did not cancel the drag");
        return false;
    }
    super::window::enable_fixture_input();
    mouse_up(source, MouseButton::Left, window, cx);
    if before.is_none() || before != checks::drag_storage_snapshot() {
        eprintln!("UI_POLISH_DRAG {id} Escape changed stored folders, ordering or outbox");
        return false;
    }
    move_mouse(source, None, window, cx);
    let _ = window.draw(cx);
    mouse_down(source, MouseButton::Left, window, cx);
    move_mouse(
        point(source.x + px(16.), source.y),
        Some(MouseButton::Left),
        window,
        cx,
    );
    move_mouse(destination, Some(MouseButton::Left), window, cx);
    let active = cx.has_active_drag();
    if !active {
        eprintln!("UI_POLISH_DRAG {id} second drag did not stay active over the target");
    }
    if active && id == "drag-folder-deny-release" {
        let before = checks::drag_storage_snapshot();
        mouse_up(destination, MouseButton::Left, window, cx);
        return !cx.has_active_drag()
            && before.is_some()
            && before == checks::drag_storage_snapshot();
    }
    if active && commit {
        mouse_up(destination, MouseButton::Left, window, cx);
        return !cx.has_active_drag();
    }
    let _ = window.draw(cx);
    if id.starts_with("drag-hierarchy") {
        let reason = if id == "drag-hierarchy-missing" {
            "native.folder.hierarchySyncRequired"
        } else {
            "native.folder.hierarchyMismatch"
        };
        if !shell.read(cx).harness_drag_reason_is(window, reason) {
            return false;
        }
    }
    if let Some(badge) = target("drag-badge").filter(|_| active) {
        let dx = f32::from(badge.left() - destination.x);
        let dy = f32::from(badge.top() - destination.y);
        println!(
            "UI_DRAG_GEOMETRY {{\"pointer\": [{}, {}], \"badge\": [{}, {}]}}",
            f32::from(destination.x),
            f32::from(destination.y),
            f32::from(badge.left()),
            f32::from(badge.top())
        );
        dx.abs() <= 32. && (12. ..=64.).contains(&dy.abs())
    } else {
        false
    }
}

pub(super) fn committed_messages_are_in_target(shell: &Shell) -> bool {
    let ids = [fixtures::MARKETING, fixtures::PLAIN_MAIL];
    if shell
        .state
        .messages
        .iter()
        .any(|mail| ids.iter().any(|id| mail.message_id == id.to_string()))
    {
        return false;
    }
    let Ok(paths) = mailbox_core::AppPaths::default_paths() else {
        return false;
    };
    mailbox_service::ui_harness::MailboxStore::open_app_database(&paths).is_ok_and(|store| {
        ids.into_iter().all(|id| {
            store
                .message_envelope(id)
                .is_ok_and(|mail| mail.folder_id == fixtures::LOCAL_DROP)
        })
    })
}

pub(super) fn click(
    position: Point<Pixels>,
    button: MouseButton,
    window: &mut Window,
    cx: &mut App,
) {
    move_mouse(position, None, window, cx);
    let _ = window.draw(cx);
    super::window::enable_fixture_input();
    mouse_down(position, button, window, cx);
    mouse_up(position, button, window, cx);
}

fn move_mouse(
    position: Point<Pixels>,
    pressed_button: Option<MouseButton>,
    window: &mut Window,
    cx: &mut App,
) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button,
            ..MouseMoveEvent::default()
        }),
        cx,
    );
}

fn mouse_down(position: Point<Pixels>, button: MouseButton, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..MouseDownEvent::default()
        }),
        cx,
    );
}

fn mouse_up(position: Point<Pixels>, button: MouseButton, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..MouseUpEvent::default()
        }),
        cx,
    );
}
