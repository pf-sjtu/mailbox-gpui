use super::{click, fixtures, mouse_down, mouse_up, move_mouse, press_key, rows, target};
use crate::views::Shell;
use gpui_kit::{App, Entity, MouseButton, Point, Window, point, px};
use mailbox_core::AppPaths;
use mailbox_service::ui_harness::MailboxStore;
use std::cell::RefCell;
use uuid::Uuid;

thread_local! {
    static EXPECTED_SEEN: RefCell<Vec<(Uuid, bool)>> = const { RefCell::new(Vec::new()) };
}

fn store() -> Option<MailboxStore> {
    MailboxStore::open_app_database(&AppPaths::default_paths().ok()?).ok()
}

pub(in crate::harness) fn verify_marked_messages() -> bool {
    let Some(store) = store() else { return false };
    EXPECTED_SEEN.with_borrow(|rows| {
        !rows.is_empty()
            && rows.iter().all(|(id, seen)| {
                store
                    .message_envelope(*id)
                    .is_ok_and(|mail| mail.seen == *seen)
            })
    })
}

pub(super) fn drag_storage_snapshot() -> Option<String> {
    let store = store()?;
    let account = store.folder_by_id(fixtures::INBOX).ok()?.account_id;
    let folders = store.list_folders(account).ok()?;
    let order = store.list_folder_sort_orders(account).ok()?;
    let operations = store.list_pending_outbox_operations(250).ok()?;
    let mut order: Vec<_> = order.into_iter().collect();
    order.sort_unstable();
    Some(format!("{folders:?}/{order:?}/{operations:?}"))
}

pub(super) fn mark_read(
    id: &str,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let single = id == "menu-row-outside";
    let unread: Vec<Uuid> = shell
        .read(cx)
        .state
        .messages
        .iter()
        .filter(|row| !row.seen && row.folder_id == fixtures::INBOX.to_string())
        .filter_map(|row| row.message_id.parse().ok())
        .collect();
    if unread.len() < 6 || unread.first() != Some(&fixtures::MARKETING) {
        eprintln!(
            "UI_POLISH_MARK {id}: 未读数 {} 或首行不是预期夹具",
            unread.len()
        );
        return false;
    }
    let initial = if single { &unread[1..4] } else { &unread[..5] };
    shell.update(cx, |shell, cx| {
        shell.state.checked = initial.iter().map(ToString::to_string).collect();
        cx.notify();
    });
    let _ = window.draw(cx);
    let Some(position) = rows::position(fixtures::MARKETING) else {
        eprintln!("UI_POLISH_MARK {id}: 缺少触发行布局");
        return false;
    };
    click(position, MouseButton::Right, window, cx);
    let _ = window.draw(cx);
    let Some((_, items)) = shell.read(cx).harness_menu_signature() else {
        eprintln!("UI_POLISH_MARK {id}: 菜单未打开");
        return false;
    };
    let checked = &shell.read(cx).state.checked;
    if items.len() != 11
        || !items[4].1
        || items[0].1 != single
        || (single && (checked.len() != 1 || !checked.contains(&fixtures::MARKETING.to_string())))
        || (!single && checked.len() != 5)
    {
        eprintln!(
            "UI_POLISH_MARK {id}: 菜单动作或选择集合不符，勾选 {}",
            checked.len()
        );
        return false;
    }
    if single {
        for _ in 0..4 {
            press_key("down", window, cx);
        }
    } else {
        press_key("up", window, cx);
        if shell
            .read(cx)
            .harness_menu_current()
            .is_none_or(|(_, reason)| reason.is_none())
        {
            eprintln!("UI_POLISH_MARK {id}: 向上导航未到禁用项");
            return false;
        }
        press_key("enter", window, cx);
        if shell.read(cx).harness_menu_signature().is_none() {
            eprintln!("UI_POLISH_MARK {id}: Enter 关闭了禁用项目菜单");
            return false;
        }
        press_key("down", window, cx);
    }
    if shell
        .read(cx)
        .harness_menu_current()
        .map(|(label, _)| label)
        != Some(items[4].0)
    {
        eprintln!("UI_POLISH_MARK {id}: 未聚焦标为已读");
        return false;
    }
    let count = if single { 1 } else { 5 };
    EXPECTED_SEEN.with_borrow_mut(|expected| {
        *expected = unread
            .into_iter()
            .enumerate()
            .map(|(index, mail)| (mail, index < count))
            .collect();
    });
    press_key("enter", window, cx);
    shell.read(cx).harness_menu_signature().is_none()
}

pub(super) fn edge_menu(
    last: bool,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let viewport = window.viewport_size();
    let row = shell
        .read(cx)
        .state
        .messages
        .iter()
        .filter_map(|mail| rows::bounds(mail.message_id.parse().ok()?))
        .filter(|bounds| bounds.center().y < viewport.height - px(26.))
        .max_by_key(|bounds| bounds.center().y);
    let Some(row) = row else { return false };
    let trigger = point(row.right() - px(24.), row.center().y);
    click(trigger, MouseButton::Right, window, cx);
    let _ = window.draw(cx);
    let Some(menu) = target("context-menu") else {
        eprintln!("UI_POLISH_EDGE missing menu bounds");
        return false;
    };
    if menu.left() < px(0.)
        || menu.right() > viewport.width
        || menu.top() < px(0.)
        || menu.bottom() > viewport.height
        || menu.bottom() > row.top()
    {
        eprintln!("UI_POLISH_EDGE menu={menu:?} trigger={row:?}");
        return false;
    }
    let Some((_, items)) = shell.read(cx).harness_menu_signature() else {
        return false;
    };
    let Some((label, true)) = items.last().copied() else {
        eprintln!("UI_POLISH_EDGE last item disabled: {:?}", items.last());
        return false;
    };
    if !matches!(label, "删除" | "Delete") {
        eprintln!("UI_POLISH_EDGE unexpected last item: {label}");
        return false;
    }
    for _ in 1..items.len() {
        press_key("down", window, cx);
        let _ = window.draw(cx);
    }
    let last_bounds = target(&format!("context-item-{}", items.len() - 1));
    let visible =
        last_bounds.is_some_and(|row| row.top() >= menu.top() && row.bottom() <= menu.bottom());
    if !visible || shell.read(cx).harness_menu_current() != Some((label, None)) {
        eprintln!(
            "UI_POLISH_EDGE last={last_bounds:?} viewport={menu:?}, current={:?}",
            shell.read(cx).harness_menu_current()
        );
        return false;
    }
    if !last {
        press_key("escape", window, cx);
        click(trigger, MouseButton::Right, window, cx);
    }
    true
}

pub(super) fn ordinary_folder_menu(
    id: &str,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let folder = if id.ends_with("-junk") {
        fixtures::ORDINARY_JUNK
    } else {
        fixtures::ORDINARY_TRASH
    };
    target(&format!("folder-{folder}")).is_some_and(|bounds| {
        click(bounds.center(), MouseButton::Right, window, cx);
        shell
            .read(cx)
            .harness_menu_signature()
            .is_some_and(|(_, items)| items.len() == 4 && !items[2].1 && !items[3].1)
    })
}

pub(super) fn jump_to_attachments(
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(jump) = super::super::window::target("reader-attachments") else {
        eprintln!("UI_ATTACHMENT missing compact jump geometry");
        return false;
    };
    click(jump, MouseButton::Left, window, cx);
    let _ = window.draw(cx);
    let at_tail = shell.read(cx).harness_reader_at_tail();
    let attachment = target("reader-attachment");
    eprintln!("UI_ATTACHMENT tail={at_tail}, button={attachment:?}");
    at_tail
}

pub(super) fn reader_occupancy(window: &Window) -> bool {
    let Some(body) = target("reader-text-1") else {
        return false;
    };
    let height = f32::from(window.viewport_size().height);
    let content = (height - f32::from(body.top())) / height;
    let top = f32::from(body.top());
    eprintln!(
        "UI_READER_OCCUPANCY {{\"body_top\":{top},\"client_height\":{height},\"proportion\":{content:.4}}}"
    );
    content >= 0.60
}

pub(super) fn copy_address(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(address) = target("header-address") else {
        return false;
    };
    click(address.center(), MouseButton::Right, window, cx);
    let Some((title, items)) = shell.read(cx).harness_menu_signature() else {
        return false;
    };
    if title != "morgan@studio.invalid" || items.len() != 3 || !items[0].1 {
        return false;
    }
    press_key("enter", window, cx);
    if shell.read(cx).harness_reader_clipboard() != Some(title.as_str()) {
        return false;
    }
    click(address.center(), MouseButton::Right, window, cx);
    shell.read(cx).harness_menu_signature().is_some()
}

pub(super) fn copy_link(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(link) = target("reader-link").map(|bounds| bounds.center()) else {
        eprintln!("UI_POLISH_LINK 缺少链接布局");
        return false;
    };
    click(link, MouseButton::Right, window, cx);
    let _ = window.draw(cx);
    let Some((_, items)) = shell.read(cx).harness_menu_signature() else {
        eprintln!("UI_POLISH_LINK 未打开链接菜单");
        return false;
    };
    if items.len() != 3 || !items[2].1 {
        eprintln!("UI_POLISH_LINK 缺少复制链接地址动作");
        return false;
    }
    if shell.read(cx).harness_link_confirmation_is_open() {
        eprintln!("UI_POLISH_LINK 右键也打开了确认");
        return false;
    }
    for _ in 0..3 {
        if shell
            .read(cx)
            .harness_menu_current()
            .map(|(label, _)| label)
            == Some(items[2].0)
        {
            break;
        }
        press_key("down", window, cx);
    }
    press_key("enter", window, cx);
    if shell.read(cx).harness_reader_clipboard() != Some("https://field.invalid/january") {
        eprintln!("UI_POLISH_LINK 未复制预期 URL");
        return false;
    }
    super::super::window::enable_fixture_input();
    click(link, MouseButton::Left, window, cx);
    if !shell.read(cx).harness_link_confirmation_is_open() {
        eprintln!("UI_POLISH_LINK 左键未打开确认");
        return false;
    }
    let _ = window.draw(cx);
    press_key("escape", window, cx);
    if shell.read(cx).harness_link_confirmation_is_open() {
        eprintln!("UI_POLISH_LINK Escape 未关闭确认");
        return false;
    }
    select_text(link, point(link.x + px(56.), link.y), window, cx);
    if shell.read(cx).harness_link_confirmation_is_open() {
        eprintln!("UI_POLISH_LINK 拖选打开了确认");
        return false;
    }
    click(link, MouseButton::Right, window, cx);
    shell.read(cx).harness_menu_signature().is_some()
        && !shell.read(cx).harness_link_confirmation_is_open()
}

pub(super) fn compact_header(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(details) = super::super::window::target("reader-details") else {
        eprintln!("UI_POLISH_HEADER 缺少详情按钮");
        return false;
    };
    click(details, MouseButton::Left, window, cx);
    let _ = window.draw(cx);
    for (name, expected) in [
        ("header-compact-address", Some("morgan@studio.invalid")),
        ("header-compact-date", None),
    ] {
        let Some(text) = target(name) else {
            eprintln!("UI_POLISH_HEADER 缺少 {name} 布局");
            return false;
        };
        let start = point(text.left() + px(1.), text.center().y);
        let end = point(text.right() - px(1.), text.center().y);
        select_text(start, end, window, cx);
        press_key("ctrl-c", window, cx);
        if !shell
            .read(cx)
            .harness_reader_clipboard()
            .is_some_and(|text| {
                expected.map_or_else(
                    || text.chars().filter(char::is_ascii_digit).count() >= 4,
                    |value| text == value,
                )
            })
        {
            eprintln!(
                "UI_POLISH_HEADER {name} 复制未匹配夹具: {:?}",
                shell.read(cx).harness_reader_clipboard()
            );
            return false;
        }
    }
    true
}

pub(super) fn copy_remote_body(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) -> bool {
    let Some(body) = target("reader-text-1") else {
        return false;
    };
    click(body.center(), MouseButton::Left, window, cx);
    press_key("ctrl-a", window, cx);
    press_key("ctrl-c", window, cx);
    shell
        .read(cx)
        .harness_reader_clipboard()
        .is_some_and(|text| {
            text.starts_with("Your order is ready\n")
                && text.contains("south entrance.")
                && !text.contains("Collection desk map")
                && !text.contains("parcel.invalid")
        })
}

pub(super) fn sorting_edge(
    id: &str,
    shell: &Entity<Shell>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let shell = shell.read(cx);
    let bounds = if id == "drag-account-order" {
        shell
            .state
            .accounts
            .iter()
            .filter_map(|account| target(&format!("account-{}", account.account_id)))
            .collect::<Vec<_>>()
    } else {
        shell
            .state
            .folders
            .values()
            .flatten()
            .filter(|folder| {
                matches!(folder.name.as_str(), "Projects" | "Reports") && folder.parent_id.is_none()
            })
            .filter_map(|folder| target(&format!("folder-{}", folder.folder_id)))
            .collect::<Vec<_>>()
    };
    let mut bounds = bounds;
    bounds.sort_by_key(gpui_kit::Bounds::top);
    let [first, second, ..] = bounds.as_slice() else {
        return false;
    };
    let source = point(second.left() + px(70.), second.center().y);
    let destination = point(first.left() + px(70.), first.top() + px(3.));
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
    cx.has_active_drag()
}

fn select_text(
    start: Point<gpui_kit::Pixels>,
    end: Point<gpui_kit::Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    super::super::window::enable_fixture_input();
    move_mouse(start, None, window, cx);
    let _ = window.draw(cx);
    mouse_down(start, MouseButton::Left, window, cx);
    move_mouse(end, Some(MouseButton::Left), window, cx);
    let _ = window.draw(cx);
    mouse_up(end, MouseButton::Left, window, cx);
    let _ = window.draw(cx);
}
