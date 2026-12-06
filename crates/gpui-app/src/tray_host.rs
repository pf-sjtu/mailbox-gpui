//! 在 GPUI 的 Windows UI 线程创建并持有系统托盘。

use std::sync::mpsc::Sender;

use muda::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{i18n::I18n, theme::MailboxTheme};

/// 由原生事件转换的宿主命令。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayEvent {
    /// 唤醒或重建主窗口。
    Show,
    /// 由应用统一执行关闭及预览清理。
    Quit,
}

/// 托盘资源须在运行事件循环的同一线程持有和销毁。
pub struct TrayHost {
    icon: TrayIcon,
    show: MenuId,
    quit: MenuId,
    sender: Sender<TrayEvent>,
}

impl TrayHost {
    /// 创建本地化托盘菜单并绑定到应用事件通道。
    ///
    /// # Errors
    /// 图标或菜单创建失败时返回原生错误。
    pub fn new(i18n: I18n, theme: MailboxTheme, sender: Sender<TrayEvent>) -> Result<Self, String> {
        let show = MenuItem::new(i18n.text("native.shell.trayShow"), true, None);
        let quit = MenuItem::new(i18n.text("native.shell.trayQuit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&show, &quit])
            .map_err(|error| error.to_string())?;
        let icon = branded_icon()
            .map_or_else(|| Icon::from_rgba(icon_pixels(theme), 24, 24), Ok)
            .map_err(|error| error.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Mailbox")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            icon,
            show: show.id().clone(),
            quit: quit.id().clone(),
            sender,
        })
    }

    /// 清空在当前 UI 消息循环中产生的托盘事件。
    pub fn pump(&self) {
        for event in MenuEvent::receiver().try_iter() {
            let command = if event.id == self.show {
                Some(TrayEvent::Show)
            } else if event.id == self.quit {
                Some(TrayEvent::Quit)
            } else {
                None
            };
            if let Some(command) = command {
                let _ = self.sender.send(command);
            }
        }
        for event in TrayIconEvent::receiver().try_iter() {
            if matches!(event, TrayIconEvent::Click { id, button: MouseButton::Left, button_state: MouseButtonState::Up, .. } if id == self.icon.id())
            {
                let _ = self.sender.send(TrayEvent::Show);
            }
        }
    }
}

fn branded_icon() -> Option<Icon> {
    let png = include_bytes!("../../service/icons/32x32.png");
    let pixels = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = pixels.dimensions();
    Icon::from_rgba(pixels.into_raw(), width, height).ok()
}

fn icon_pixels(theme: MailboxTheme) -> Vec<u8> {
    let [_, r, g, b] = theme.primary.to_be_bytes();
    let [_, ink_r, ink_g, ink_b] = theme.primary_foreground.to_be_bytes();
    (0_i32..24)
        .flat_map(|y| {
            (0_i32..24).flat_map(move |x| {
                let ink = y == 7
                    || y == 17
                    || x == 4
                    || x == 19
                    || (y <= 13 && y == 7 + (x - 4).min(19 - x));
                if !(2..22).contains(&x) || !(3..21).contains(&y) {
                    [0, 0, 0, 0]
                } else if ink {
                    [ink_r, ink_g, ink_b, 255]
                } else {
                    [r, g, b, 255]
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::branded_icon;

    #[test]
    fn mailbox_brand_png_creates_a_native_tray_icon() {
        let png = include_bytes!("../../service/icons/32x32.png");
        let pixels = image::load_from_memory(png).unwrap().into_rgba8();
        assert_eq!(pixels.dimensions(), (32, 32));
        assert!(pixels.pixels().any(|pixel| pixel[3] != 0));
        assert!(branded_icon().is_some());
    }
}
