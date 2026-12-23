//! Icons built into the app: Octicons, and what gpui-kit's own components need.

use std::borrow::Cow;

use gpui_kit::{
    AssetSource, IntoElement, Result, SharedString, Styled, Svg, assets::Assets as KitAssets, component::Icon, px, svg,
};

use crate::{icons, icons::Octicon, theme::color};

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match icons::svg(path) {
            Some(svg) => Ok(Some(Cow::Borrowed(svg))),
            None => KitAssets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        KitAssets.list(path)
    }
}

/// A 16 px icon in a palette color.
pub fn octicon(icon: Octicon, hex: u32) -> Svg {
    svg().path(icon.path()).size(px(16.)).flex_none().text_color(color(hex))
}

impl From<Octicon> for Icon {
    fn from(icon: Octicon) -> Self {
        Icon::empty().path(icon.path())
    }
}

/// An icon inside a circle, as GitHub's timeline uses.
pub fn badge(icon: Octicon, fg: u32, bg: u32) -> impl IntoElement {
    use gpui_kit::ParentElement;
    gpui_kit::div()
        .size(px(32.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color(bg))
        .child(octicon(icon, fg))
}
