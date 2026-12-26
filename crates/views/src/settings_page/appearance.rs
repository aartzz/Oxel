//! How Oxel looks. Every choice shows in the preview, also one that is only pointed at.

use std::mem::take;

use gpui_kit::{prelude::*, *};
use settings::{Dates, Density, Mode, Theme};
use ui::{Accent, ActiveLook, Button, Input, InputEvent, InputState, Tooltip, color, theme};

use super::{
    preview::{self, Shape, Trying},
    rows::{EDGE, HasMenus, OpenMenu, group, menu_row, page, row, segmented, set, stepper, toggle_row},
    themes::{ThemeEvent, ThemeMenu, swatch},
};
use crate::{
    SettingsChanged,
    bits::{hstack, vstack},
    hub,
    profile::graph,
};

const MODES: &[(&str, &str, Mode)] =
    &[("System", "system", Mode::System), ("Light", "light", Mode::Light), ("Dark", "dark", Mode::Dark)];
const DENSITIES: &[(&str, &str, Density)] =
    &[("Comfortable", "comfortable", Density::Comfortable), ("Compact", "compact", Density::Compact)];
const DATES: &[(&str, &str, Dates)] = &[("Relative", "relative", Dates::Relative), ("Full", "full", Dates::Full)];

const GAP: f32 = 32.;
/// From this width of the window on, the rows keep enough room with the preview next to them.
const BESIDE: f32 = 1220.;

pub struct Appearance {
    accent_input: Entity<InputState>,
    /// What was typed there last is not a color.
    accent_wrong: bool,
    /// For the dark theme, or for the light one.
    menu: OpenMenu<bool>,
    /// What the preview shows in place of the settings.
    pub(super) trying: Trying,
    focus: FocusHandle,
}

/// What the user typed as a color. The `#` can be left out.
fn typed(text: &str) -> Option<Accent> {
    Accent::parse(text).or_else(|| Accent::parse(&format!("#{text}")))
}

/// What the field for a color of one's own has in it.
fn own_color(cx: &App) -> String {
    match Accent::parse(&hub(cx).read(cx).settings.theme.accent) {
        Some(own @ Accent::Own(_)) => own.id(),
        _ => String::new(),
    }
}

/// The field for an accent color of one's own.
fn accent_input(window: &mut Window, cx: &mut Context<Appearance>) -> Entity<InputState> {
    let now = own_color(cx);
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("#8957e5").default_value(now));
    cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| match event {
        InputEvent::Change => {
            if take(&mut this.accent_wrong) {
                cx.notify();
            }
        }
        InputEvent::Blur | InputEvent::PressEnter { .. } => {
            let text = input.read(cx).value().trim().to_string();
            let now = own_color(cx);
            match typed(&text) {
                _ if text == now => {}
                // Emptied: back to the usual one.
                _ if text.is_empty() => set(&["theme", "accent"], Accent::Theme.id(), cx),
                Some(accent) => set(&["theme", "accent"], accent.id(), cx),
                None => this.accent_wrong = true,
            }
            cx.notify();
        }
        _ => {}
    })
    .detach();
    input
}

impl Appearance {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, _: &SettingsChanged, window, cx| {
            this.refresh_accent(window, cx);
            this.trying.follow(cx);
            cx.notify();
        })
        .detach();
        Self {
            accent_input: accent_input(window, cx),
            accent_wrong: false,
            menu: OpenMenu::none(),
            trying: Trying::new(cx),
            focus: cx.focus_handle(),
        }
    }

    /// The settings changed, here or in the file.
    fn refresh_accent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = own_color(cx);
        if self.accent_input.read(cx).value().as_ref() != now.as_str() && !self.accent_wrong {
            self.accent_input.update(cx, |input, cx| input.set_value(now, window, cx));
        }
    }

    fn accent_row(&self, chosen: &str, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let chosen = Accent::parse(chosen).unwrap_or_default();
        // The colors as they are without an accent, or the first one would be whatever is chosen.
        let plain = theme::palette(p.id).unwrap_or(p);
        let own = matches!(chosen, Accent::Own(_)).then_some(chosen);
        let circles = Accent::ALL.into_iter().chain(own).enumerate().map(|(i, accent)| {
            let (selected, hex) = (accent == chosen, accent.color(plain));
            div()
                .id(("accent", i))
                .role(Role::Button)
                .aria_label(accent.name())
                .aria_selected(selected)
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if selected { color(p.fg_default) } else { transparent_black() })
                .cursor_pointer()
                .when(!selected, |d| d.hover(|s| s.border_color(color(p.border_default))))
                .tooltip(move |window, cx| Tooltip::new(accent.name()).build(window, cx))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| this.trying.point_accent(accent, *over, cx)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.accent_wrong = false;
                    set(&["theme", "accent"], accent.id(), cx);
                }))
                .child(div().size(px(20.)).rounded_full().bg(color(hex)))
        });
        let circles: Vec<_> = circles.collect();
        let help = match self.accent_wrong {
            true => "That is not a color. Write it like #8957e5.",
            false => "Main buttons and the contribution graph.",
        };
        let own = div().w(px(92.)).child(Input::new(&self.accent_input).aria_label("Accent color of your own"));
        // Below its words: next to the preview there is no room for all of it in one row.
        vstack(8.)
            .child(row("Accent color", help, false, own, cx))
            // The ring around the chosen one stands out, so that the colors are in line with the words.
            .child(hstack(2.).flex_wrap().ml(px(-EDGE)).children(circles))
    }

    /// Without an accent there is nothing that links could take.
    fn accent_links_row(&self, theme: &Theme, cx: &App) -> Div {
        let none = Accent::parse(&theme.accent).unwrap_or_default() == Accent::Theme;
        let help = match none {
            true => "Pick an accent color first.",
            false => "Also on unread dots, selection and the focus ring.",
        };
        toggle_row("Accent on links too", help, &["theme", "accent_links"], theme.accent_links && !none, none, cx)
    }

    /// The styles of the contribution graph, each with its squares.
    fn graph_row(&self, theme: &Theme, cx: &App) -> Div {
        let p = cx.palette();
        let accent = cx.look().accent;
        let styles = graph::STYLES.iter().map(|style| {
            let on = style.id == theme.graph;
            let shades = (style.shades)(p, accent);
            div()
                .id(style.key)
                .role(Role::Button)
                .aria_label(format!("{} style", style.name))
                .aria_selected(on)
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
                .bg(color(if on { p.bg_accent_muted } else { p.bg_default }))
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(color(p.control_transparent_bg_hover))))
                .on_click(|_, _, cx| set(&["theme", "graph"], style.key, cx))
                .child(hstack(style.gap).children(shades.map(|shade| graph::square(style, shade, 11., p.dark))))
                .child(style.name)
        });
        row("Contribution graph", "How it looks on profiles.", false, hstack(8.).children(styles), cx)
    }

    fn theme_row(&self, dark: bool, chosen: &str, cx: &mut Context<Self>) -> Div {
        let chosen = theme::choose(chosen, dark);
        let (title, help) = match dark {
            false => ("Light theme", "Used in light mode."),
            true => ("Dark theme", "Used in dark mode."),
        };
        let button = Button::new(title)
            .accessibility_label(format!("{title}: {}", chosen.name))
            .child(swatch(chosen))
            .child(chosen.name);
        menu_row(&self.menu, dark, title, help, button, cx)
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu.close();
        self.trying.theme = None;
        self.focus.focus(window, cx);
        cx.notify();
    }
}

impl HasMenus for Appearance {
    type Setting = bool;

    fn menu(&mut self) -> &mut OpenMenu<bool> {
        &mut self.menu
    }

    fn open_menu(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let themes = &hub(cx).read(cx).settings.theme;
        let (key, chosen) = if dark { ("dark", &themes.dark) } else { ("light", &themes.light) };
        let chosen = theme::choose(chosen, dark);
        let menu = cx.new(|cx| ThemeMenu::new(chosen, dark, cx));
        cx.subscribe_in(&menu, window, move |this, _, event: &ThemeEvent, window, cx| {
            match event {
                ThemeEvent::Pointed(theme) => {
                    this.trying.theme = Some(*theme);
                    return cx.notify();
                }
                ThemeEvent::Chosen(id) => {
                    this.trying.side = Some(dark);
                    set(&["theme", key], *id, cx);
                }
                ThemeEvent::Closed => {}
            }
            this.close_menu(window, cx);
        })
        .detach();
        self.trying.theme = Some(chosen);
        menu.focus_handle(cx).focus(window, cx);
        self.menu.show(dark, menu.into());
        cx.notify();
    }
}

impl Render for Appearance {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = hub(cx).read(cx).settings.clone();
        // Next to the settings where both have room, and there it stays while they scroll.
        let beside = window.viewport_size().width >= px(BESIDE);
        let preview = self.preview(&s, if beside { Shape::Tall } else { Shape::Flat }, cx);
        let (above, aside) = if beside { (None, Some(preview)) } else { (Some(preview), None) };

        let mode = segmented(&["theme", "mode"], s.theme.mode, MODES, cx);
        let theme = group("Theme", cx)
            .child(row("Theme mode", "Match macOS or pick light or dark.", false, mode, cx))
            .child(self.theme_row(false, &s.theme.light, cx))
            .child(self.theme_row(true, &s.theme.dark, cx))
            .child(self.accent_row(&s.theme.accent, cx))
            .child(self.accent_links_row(&s.theme, cx));

        let size = stepper("interface size", &["font", "size"], s.font.size, 10, 24);
        let code_size = stepper("code size", &["font", "code_size"], s.font.code_size, 9, 24);
        let density = segmented(&["density"], s.density, DENSITIES, cx);
        let dates = segmented(&["dates"], s.dates, DATES, cx);
        let sizes = group("Text and spacing", cx)
            .child(row("Interface size", "Menus, lists and comments.", false, size, cx))
            .child(row("Code size", "Diffs and code blocks.", false, code_size, cx))
            .child(row("Density", "Adjust spacing in lists and toolbars.", false, density, cx))
            .child(row("Dates", "Show \"3 days ago\" or the full local date and time.", false, dates, cx));

        let profiles = group("Profiles", cx).child(self.graph_row(&s.theme, cx));

        let groups = above.into_iter().chain([theme, sizes, profiles]);
        let page = page("appearance-settings", groups, cx).when(beside, |d| d.pr(px(preview::WIDTH + GAP)));
        // The preview lies over the page, so the wheel scrolls the settings from there too.
        let aside = aside.map(|preview| div().absolute().top_0().right_0().w(px(preview::WIDTH)).child(preview));
        div().track_focus(&self.focus).relative().size_full().child(page).children(aside)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_color_can_be_typed_without_its_sign() {
        assert_eq!(typed("8957e5"), Some(Accent::Own(0x8957_e5ff)));
        assert_eq!((typed("#85e"), typed("teal")), (Some(Accent::Own(0x8855_eeff)), Some(Accent::Teal)));
        assert_eq!((typed("mauve"), typed("")), (None, None));
    }

    #[gpui_kit::test]
    fn a_theme_is_seen_before_it_is_chosen(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        cx.update(crate::bind_keys);
        let page = cx.add_window(Appearance::new);
        let seen = |cx: &mut TestAppContext| {
            let shown = |page: &mut Appearance, _: &mut Window, cx: &mut Context<Appearance>| {
                let theme = hub(cx).read(cx).settings.theme.clone();
                page.trying.palette(&theme, cx)
            };
            page.update(cx, shown).unwrap()
        };
        let open = |cx: &mut TestAppContext| {
            page.update(cx, |page, window, cx| page.open_menu(true, window, cx)).unwrap();
            cx.run_until_parked();
        };
        let file = dir.path().join("settings.toml");
        assert_eq!(seen(cx).id, "light");

        // Opening the menu for the dark theme shows that one.
        open(cx);
        assert_eq!(seen(cx).id, "dark");
        cx.simulate_keystrokes(page.into(), "down");
        let pointed = seen(cx);
        assert!(pointed.dark && pointed.id != "dark", "{}", pointed.id);
        cx.simulate_keystrokes(page.into(), "escape");
        assert_eq!(seen(cx).id, "light");
        assert!(!file.exists(), "pointing at a theme wrote the settings");

        // The same for an accent, which goes on top of the theme.
        let green = seen(cx).button_primary_bg_rest;
        let point = |over, cx: &mut TestAppContext| {
            page.update(cx, |page, _, cx| page.trying.point_accent(ui::Accent::Purple, over, cx)).unwrap();
        };
        point(true, cx);
        assert_ne!(seen(cx).button_primary_bg_rest, green);
        point(false, cx);
        assert_eq!(seen(cx).button_primary_bg_rest, green);
        assert!(!file.exists());

        // The chosen one stays, and the preview stays dark with it.
        open(cx);
        cx.simulate_keystrokes(page.into(), "down enter");
        assert_eq!(seen(cx).id, pointed.id);
        assert!(std::fs::read_to_string(&file).unwrap().contains(pointed.id));
    }
}
