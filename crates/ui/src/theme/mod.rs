//! GitHub's themes, applied to our own drawing and to gpui-kit's components.

mod palettes;

use gpui_kit::{
    App, Global, Hsla, Pixels, SharedString, Window, WindowAppearance,
    component::{Theme, ThemeMode},
    px, rgba,
};

pub use palettes::{PALETTES, Palette};

pub fn palette(id: &str) -> Option<&'static Palette> {
    PALETTES.iter().find(|p| p.id == id)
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
    /// `None` follows the system.
    pub force_dark: Option<bool>,
    pub ui_font: SharedString,
    pub code_font: SharedString,
    pub text_size: Pixels,
    pub code_size: Pixels,
    pub compact: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            light: "light".into(),
            dark: "dark".into(),
            force_dark: None,
            ui_font: ".SystemUIFont".into(),
            code_font: if cfg!(target_os = "macos") { "Menlo".into() } else { SharedString::default() },
            text_size: px(14.),
            code_size: px(12.),
            compact: false,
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
        self.try_global::<Current>().map_or(&PALETTES[0], |c| c.palette)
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
    let p = palette(id).unwrap_or(if dark {
        PALETTES.iter().find(|p| p.dark).unwrap_or(&PALETTES[0])
    } else {
        &PALETTES[0]
    });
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
