//! Icons built into the app: Octicons, and what gpui-kit's own components need.

use std::borrow::Cow;

use gpui_kit::{
    App, AssetSource, Img, IntoElement, Result, SharedString, Styled, Svg,
    assets::Assets as KitAssets,
    component::{Icon, menu::PopupMenuItem},
    img, px, svg,
};

use crate::{
    icons,
    icons::Octicon,
    theme::{ActiveLook, color},
};

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("emblem/") {
            return Ok(sized_emblem(name).map(|svg| Cow::Owned(svg.into_bytes())));
        }
        match icons::svg(path) {
            Some(svg) => Ok(Some(Cow::Borrowed(svg))),
            None => KitAssets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        KitAssets.list(path)
    }
}

/// The drawing for a name such as `dark-32`. GPUI makes a picture as large as the drawing says it
/// is, and this one is 1172 units wide: 54 MB for a mark in the corner.
fn sized_emblem(name: &str) -> Option<String> {
    let (theme, size) = name.split_once('-')?;
    let size: u32 = size.parse().ok()?;
    let svg = match theme {
        "dark" => include_str!("../assets/emblem/dark.svg"),
        "light" => include_str!("../assets/emblem/light.svg"),
        _ => return None,
    };
    Some(svg.replacen("viewBox", &format!("width=\"{size}\" height=\"{size}\" viewBox"), 1))
}

/// Oxel's own mark, without the background it has in the Dock.
pub fn emblem(size: f32, cx: &App) -> Img {
    emblem_on(cx.palette().dark, size)
}

/// The mark on a dark or a light page, which need not be the one in use.
pub fn emblem_on(dark: bool, size: f32) -> Img {
    // The branch is white in the dark, which would vanish on a light page.
    let theme = if dark { "dark" } else { "light" };
    img(SharedString::from(format!("emblem/{theme}-{}", size.round()))).size(px(size)).flex_none()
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

/// An entry of a menu, with GitHub's room around the icon. The component's own is smaller.
/// Without an icon the words still line up with the other entries.
pub fn menu_item(label: impl Into<SharedString>, icon: impl Into<Option<Octicon>>) -> PopupMenuItem {
    let icon = icon.into().map_or_else(Icon::empty, Icon::from);
    PopupMenuItem::new(label).icon(icon.size(px(16.)).mr(px(4.)))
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

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::sized_emblem;

    #[test]
    fn the_emblem_is_only_as_large_as_it_shows() {
        let svg = sized_emblem("dark-32").unwrap();
        assert!(svg.starts_with("<svg") && svg.contains(r#"width="32" height="32" viewBox"#));
        assert!(sized_emblem("dark").is_none() && sized_emblem("blue-32").is_none());
    }
}
