//! 同步原生窗口的非客户区配色。
#![allow(unsafe_code)]

use std::{mem::size_of, ptr};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    },
};

/// 用实际窗口主题更新标题栏。颜色采用 `0xRRGGBB`，系统不支持的属性保持默认。
pub fn set_titlebar_theme(hwnd: isize, dark: bool, background: u32, foreground: u32) {
    let hwnd = HWND(hwnd as *mut _);
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark)),
        (DWMWA_CAPTION_COLOR, colorref(background)),
        (DWMWA_TEXT_COLOR, colorref(foreground)),
    ] {
        // HWND 只按值交给 DWM，属性数据在同步调用结束前始终有效。
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                ptr::from_ref(&value).cast(),
                u32::try_from(size_of::<u32>()).unwrap_or(4),
            )
        };
    }
}

const fn colorref(rgb: u32) -> u32 {
    let [_, red, green, blue] = rgb.to_be_bytes();
    u32::from_le_bytes([red, green, blue, 0])
}

#[test]
fn caption_colors_use_win32_channel_order() {
    assert_eq!(colorref(0x12_34_56), 0x56_34_12);
    assert_eq!(colorref(0xf8_f6_f2), 0xf2_f6_f8);
}
