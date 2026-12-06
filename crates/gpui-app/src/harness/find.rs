//! 在真实查找输入中验证开头与段落末尾之间的键盘步进。
use super::window::press_key;
use crate::views::Shell;
use gpui_kit::{AnyWindowHandle, AsyncApp, BackgroundExecutor, Entity};
use std::time::Duration;

pub(super) async fn exercise_find(
    handle: AnyWindowHandle,
    shell: &Entity<Shell>,
    timer: &BackgroundExecutor,
    cx: &mut AsyncApp,
) -> bool {
    timer.timer(Duration::from_millis(150)).await;
    for (key, index) in [
        ("shift-enter", 2),
        ("enter", 1),
        ("enter", 2),
        ("shift-enter", 1),
        ("enter", 2),
    ] {
        cx.update(|cx| {
            let _ = handle.update(cx, |_, w, cx| press_key(key, w, cx));
        });
        timer.timer(Duration::from_millis(150)).await;
        let found = cx.update(|cx| shell.read(cx).harness_reader_matches());
        if found != (index, 2) {
            eprintln!("UI_FIND {key}: {found:?}, expected ({index}, 2)");
            return false;
        }
    }
    true
}
