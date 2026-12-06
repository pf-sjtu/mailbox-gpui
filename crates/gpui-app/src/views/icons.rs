//! 应用各区域共用的 Lucide 图标。
pub(crate) use gpui_kit::assets::IconName;
use gpui_kit::{Styled, component::Icon, px, rgb};

pub(crate) fn icon(name: IconName, size: f32, color: u32) -> Icon {
    Icon::new(name)
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}
