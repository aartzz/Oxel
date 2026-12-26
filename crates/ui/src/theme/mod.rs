//! The themes, applied to our own drawing and to gpui-kit's components.

mod accent;
mod mix;
mod palettes;
mod schemes;

use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use gpui_kit::{
    App, FontFeatures, Global, Hsla, Pixels, SharedString, Window, WindowAppearance,
    component::{Theme, ThemeMode},
    px, rgba,
};

pub use accent::Accent;
pub use mix::{contrast, readable};
pub use palettes::Palette;

use palettes::PALETTES as GITHUB;

use crate::highlight::editor_theme;

/// Every theme there is: GitHub's own first, then the others.
pub fn palettes() -> &'static [Palette] {
    static ALL: LazyLock<Vec<Palette>> =
        LazyLock::new(|| GITHUB.iter().copied().chain(schemes::SCHEMES.iter().map(schemes::palette)).collect());
    &ALL
}

pub fn palette(id: &str) -> Option<&'static Palette> {
    palettes().iter().find(|p| p.id == id)
}

/// Whether a theme is one of GitHub's.
pub fn is_github(id: &str) -> bool {
    GITHUB.iter().any(|p| p.id == id)
}

/// The theme for a setting. GitHub's default if there is none of that name.
pub fn choose(id: &str, dark: bool) -> &'static Palette {
    let default = || GITHUB.iter().find(|p| p.dark == dark).unwrap_or(&GITHUB[0]);
    palette(id).unwrap_or_else(default)
}

/// A theme with an accent, for as long as the program runs. Pages hold on to a palette while
/// they change other things, so it can't belong to something that goes away. There are only as
/// many as the user tries out, 600 bytes each.
fn kept(p: Palette) -> &'static Palette {
    static KEPT: Mutex<Vec<&'static Palette>> = Mutex::new(vec![]);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = palette(p.id).into_iter().chain(kept.iter().copied()).find(|known| **known == p) {
        return known;
    }
    let new: &'static Palette = Box::leak(Box::new(p));
    kept.push(new);
    new
}

/// 0xRRGGBBAA, as in [`Palette`].
pub fn color(hex: u32) -> Hsla {
    rgba(hex).into()
}

/// How the user wants the app to look.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub light: SharedString,
    pub dark: SharedString,
    /// In place of GitHub's green, where the green says nothing.
    pub accent: Accent,
    /// Also in place of its blue, on links, unread dots, selection and the focus ring.
    pub accent_links: bool,
    /// `None` follows the system.
    pub force_dark: Option<bool>,
    pub ui_font: SharedString,
    pub code_font: SharedString,
    pub text_size: Pixels,
    pub code_size: Pixels,
    pub code_ligatures: bool,
    pub compact: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            light: "light".into(),
            dark: "dark".into(),
            accent: Accent::Theme,
            accent_links: false,
            force_dark: None,
            ui_font: ".SystemUIFont".into(),
            code_font: if cfg!(target_os = "macos") { "Menlo".into() } else { SharedString::default() },
            text_size: px(14.),
            code_size: px(12.),
            code_ligatures: true,
            compact: false,
        }
    }
}

impl Look {
    /// A theme with the user's accent.
    pub fn applied(&self, theme: &Palette) -> Palette {
        self.accent.applied(theme, self.accent_links)
    }

    /// OpenType features for code: leaves the font's defaults when ligatures are on,
    /// or turns off contextual alternates (`calt`) and standard ligatures (`liga`).
    pub fn code_features(&self) -> FontFeatures {
        if self.code_ligatures {
            FontFeatures::default()
        } else {
            static OFF: LazyLock<FontFeatures> =
                LazyLock::new(|| FontFeatures(Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)])));
            OFF.clone()
        }
    }
}

struct Current {
    look: Look,
    palette: &'static Palette,
}

impl Global for Current {}

pub trait ActiveLook {
    fn palette(&self) -> &'static Palette;
    fn look(&self) -> &Look;
}

impl ActiveLook for App {
    fn palette(&self) -> &'static Palette {
        self.try_global::<Current>().map_or(&GITHUB[0], |c| c.palette)
    }
    fn look(&self) -> &Look {
        &self.global::<Current>().look
    }
}

/// Applies a look. Call it again when the look or the system's appearance changes.
pub fn apply(look: Look, appearance: WindowAppearance, cx: &mut App) {
    let system_dark = matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark);
    let dark = look.force_dark.unwrap_or(system_dark);
    let id = if dark { &look.dark } else { &look.light };
    let p = kept(look.applied(choose(id, dark)));
    let fonts = look.clone();
    cx.set_global(Current { look, palette: p });

    Theme::change(if p.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    Theme::update(cx, |t| {
        t.font_family = fonts.ui_font;
        if !fonts.code_font.is_empty() {
            t.mono_font_family = fonts.code_font;
        }
        // The kit measures in units of this and expects 16, where its own text is 14.
        t.font_size = fonts.text_size * (16. / 14.);
        t.mono_font_size = fonts.code_size;
        t.radius = px(6.);
        t.radius_lg = px(12.);
        t.shadow = false;
        t.highlight_theme = Arc::new(editor_theme(p));
        let c = &mut t.colors;
        c.background = color(p.bg_default);
        c.foreground = color(p.fg_default);
        c.border = color(p.border_default);
        c.muted = color(p.bg_muted);
        c.muted_foreground = color(p.fg_muted);
        c.accent = color(p.control_transparent_bg_hover);
        c.accent_foreground = color(p.fg_default);
        c.link = color(p.fg_link);
        c.link_hover = color(p.fg_link);
        c.link_active = color(p.fg_link);
        c.caret = color(p.fg_default);
        c.selection = color(p.selection_bg);
        c.ring = color(p.border_accent_emphasis);
        c.input = color(p.control_border_rest);
        c.primary = color(p.button_primary_bg_rest);
        c.primary_hover = color(p.button_primary_bg_hover);
        c.primary_active = color(p.button_primary_bg_active);
        c.primary_foreground = color(p.button_primary_fg_rest);
        c.button = color(p.button_default_bg_rest);
        c.button_hover = color(p.button_default_bg_hover);
        c.button_active = color(p.button_default_bg_active);
        c.button_foreground = color(p.button_default_fg_rest);
        c.button_primary = color(p.button_primary_bg_rest);
        c.button_primary_hover = color(p.button_primary_bg_hover);
        c.button_primary_active = color(p.button_primary_bg_active);
        c.button_primary_foreground = color(p.button_primary_fg_rest);
        c.button_secondary = color(p.button_default_bg_rest);
        c.button_secondary_hover = color(p.button_default_bg_hover);
        c.button_secondary_active = color(p.button_default_bg_active);
        c.button_secondary_foreground = color(p.button_default_fg_rest);
        c.button_danger = color(p.button_danger_bg_rest);
        c.button_danger_hover = color(p.button_danger_bg_hover);
        c.button_danger_active = color(p.button_danger_bg_active);
        c.button_danger_foreground = color(p.button_danger_fg_rest);
        c.secondary = color(p.button_default_bg_rest);
        c.secondary_hover = color(p.button_default_bg_hover);
        c.secondary_active = color(p.button_default_bg_active);
        c.secondary_foreground = color(p.button_default_fg_rest);
        c.danger = color(p.bg_danger_emphasis);
        c.danger_foreground = color(p.fg_on_emphasis);
        c.success = color(p.bg_success_emphasis);
        c.success_foreground = color(p.fg_on_emphasis);
        c.warning = color(p.bg_attention_emphasis);
        c.warning_foreground = color(p.fg_on_emphasis);
        c.info = color(p.bg_accent_emphasis);
        c.info_foreground = color(p.fg_on_emphasis);
        c.popover = color(p.overlay_bg);
        c.popover_foreground = color(p.fg_default);
        c.overlay = color(p.overlay_backdrop_bg);
        c.list = color(p.bg_default);
        c.list_hover = color(p.control_transparent_bg_hover);
        c.list_active = color(p.control_transparent_bg_selected);
        c.list_active_border = color(p.border_accent_emphasis);
        c.scrollbar_thumb = color(p.bg_neutral_muted);
        c.scrollbar_thumb_hover = color(p.border_emphasis);
        c.title_bar = color(p.bg_inset);
        c.title_bar_border = color(p.border_default);
        c.tab_bar = color(p.bg_inset);
        c.tab = color(p.bg_inset);
        c.tab_active = color(p.bg_default);
        c.tab_foreground = color(p.fg_muted);
        c.tab_active_foreground = color(p.fg_default);
        c.sidebar = color(p.bg_default);
        c.sidebar_foreground = color(p.fg_default);
        c.sidebar_border = color(p.border_default);
        c.window_border = color(p.border_default);
        c.skeleton = color(p.bg_neutral_muted);
        c.progress_bar = color(p.bg_accent_emphasis);
        c.switch = color(p.bg_neutral_muted);
        c.drag_border = color(p.border_accent_emphasis);
    });
}

/// Applies the look again whenever macOS switches between light and dark.
pub fn follow_system(window: &mut Window) {
    window
        .observe_window_appearance(|window, cx| {
            let look = cx.look().clone();
            apply(look, window.appearance(), cx);
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{
        mix::{READABLE, contrast, over},
        *,
    };

    #[test]
    fn every_theme_has_its_own_name() {
        let mut ids: Vec<_> = palettes().iter().map(|p| p.id).collect();
        let mut names: Vec<_> = palettes().iter().map(|p| p.name).collect();
        for all in [&mut ids, &mut names] {
            all.sort_unstable();
            let before = all.len();
            all.dedup();
            assert_eq!(all.len(), before);
        }
    }

    #[test]
    fn an_unknown_theme_is_githubs_default() {
        assert_eq!((choose("", false).id, choose("darkest", true).id), ("light", "dark"));
        assert_eq!((choose("nord", true).id, choose("one-light", false).id), ("nord", "one-light"));
        assert!(is_github("dark-dimmed") && !is_github("nord"));
    }

    #[test]
    fn a_theme_with_an_accent_is_kept_once() {
        let nord = palette("nord").unwrap();
        assert!(std::ptr::eq(kept(*nord), nord));
        let (one, two) = (kept(Accent::Pink.applied(nord, true)), kept(Accent::Pink.applied(nord, true)));
        assert!(std::ptr::eq(one, two) && !std::ptr::eq(one, nord));
    }

    /// GitHub's colors are GitHub's business, but nothing may be lost on the way here. Its dimmed
    /// theme has links and states a little below what WCAG asks, and quiet words at 4.498 on menus.
    #[test]
    fn githubs_text_can_be_read() {
        for p in GITHUB {
            let on = |text: u32, below: u32| contrast(text, over(below, p.bg_default));
            for below in [p.bg_default, p.bg_inset, p.bg_muted, p.overlay_bg] {
                assert!(on(p.fg_default, below) >= READABLE && on(p.fg_muted, below) >= 4.49, "{}", p.id);
            }
            for below in [p.bg_default, p.bg_inset, p.bg_muted] {
                for mark in [p.fg_link, p.fg_success, p.fg_danger, p.fg_done, p.fg_attention] {
                    assert!(on(mark, below) >= 3.7, "{}: {mark:08x} on {below:08x}", p.id);
                }
            }
            assert!(contrast(p.button_primary_fg_rest, p.button_primary_bg_rest) >= READABLE, "{}", p.id);
        }
    }
}
