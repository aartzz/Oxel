//! The settings with more to choose from than fits next to each other: accent color, themes,
//! and what tabs start with.

use std::mem::take;

use gpui_kit::{component::Selectable as _, prelude::*, *};
use settings::{Start, Theme};
use sync::Priority;
use ui::{Accent, ActiveLook, Button, Input, InputEvent, InputState, Octicon, Tooltip, color, octicon, theme};

use super::{
    SettingsPage, hstack, label, set,
    themes::{ThemeEvent, ThemeMenu, swatch},
    toggle_row,
};
use crate::{
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    profile::graph,
};

/// A setting that opens a menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    LightTheme,
    DarkTheme,
    FirstTab,
    NewTab,
}

impl Choice {
    fn key(self) -> [&'static str; 2] {
        match self {
            Self::LightTheme => ["theme", "light"],
            Self::DarkTheme => ["theme", "dark"],
            Self::FirstTab => ["tabs", "first"],
            Self::NewTab => ["tabs", "new"],
        }
    }
}

/// What a tab can start with, in words.
fn place(start: &Start) -> (Octicon, SharedString) {
    match start {
        Start::Inbox => (Octicon::Inbox, "Inbox".into()),
        Start::Home => (Octicon::Home, "Home".into()),
        Start::PullRequests => (Octicon::GitPullRequest, "Pull requests".into()),
        Start::Issues => (Octicon::IssueOpened, "Issues".into()),
        Start::Profile => (Octicon::Person, "Your profile".into()),
        Start::Repository(name) => (Octicon::Repo, name.clone().into()),
    }
}

/// The places that are always there, then the chosen repository and the others, each of them once.
fn starts(chosen: &Start, repos: impl Iterator<Item = String>) -> Vec<PickerItem> {
    let mut starts = Start::PLACES.to_vec();
    for start in std::iter::once(chosen.clone()).chain(repos.map(Start::Repository)) {
        if !starts.iter().any(|s| s.id().eq_ignore_ascii_case(start.id())) {
            starts.push(start);
        }
    }
    let item = |start: Start| {
        let (icon, title) = place(&start);
        PickerItem { id: start.id().into(), title: title.into(), detail: None, visual: PickerVisual::Icon(icon) }
    };
    starts.into_iter().map(item).collect()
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
pub fn accent_input(window: &mut Window, cx: &mut Context<SettingsPage>) -> Entity<InputState> {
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

impl SettingsPage {
    /// The settings changed, here or in the file.
    pub(super) fn refresh_accent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = own_color(cx);
        if self.accent_input.read(cx).value().as_ref() != now.as_str() && !self.accent_wrong {
            self.accent_input.update(cx, |input, cx| input.set_value(now, window, cx));
        }
    }

    pub(super) fn accent_row(&self, chosen: &str, cx: &mut Context<Self>) -> Div {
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
        hstack(16.)
            .child(label("Accent color", help, false, cx).flex_1().min_w_0())
            .child(hstack(2.).flex_none().children(circles))
            .child(
                div()
                    .w(px(92.))
                    .flex_none()
                    .child(Input::new(&self.accent_input).aria_label("Accent color of your own")),
            )
    }

    /// Without an accent there is nothing that links could take.
    pub(super) fn accent_links_row(&self, theme: &Theme, cx: &App) -> Div {
        let none = Accent::parse(&theme.accent).unwrap_or_default() == Accent::Theme;
        let help = match none {
            true => "Pick an accent color first.",
            false => "Also on unread dots, selection and the focus ring.",
        };
        toggle_row("Accent on links too", help, &["theme", "accent_links"], theme.accent_links && !none, none, cx)
    }

    /// The styles of the contribution graph, each with its squares.
    pub(super) fn graph_row(&self, theme: &Theme, cx: &App) -> Div {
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
        hstack(16.)
            .child(label("Contribution graph", "How it looks on profiles.", false, cx).flex_1().min_w_0())
            .child(hstack(8.).flex_none().children(styles))
    }

    pub(super) fn theme_row(&self, dark: bool, chosen: &str, cx: &mut Context<Self>) -> Div {
        let chosen = theme::choose(chosen, dark);
        let (choice, title, help) = match dark {
            false => (Choice::LightTheme, "Light theme", "Used in light mode."),
            true => (Choice::DarkTheme, "Dark theme", "Used in dark mode."),
        };
        let button = Button::new(title)
            .accessibility_label(format!("{title}: {}", chosen.name))
            .child(swatch(chosen))
            .child(chosen.name);
        self.choice_row(choice, title, help, button, cx)
    }

    pub(super) fn tab_row(&self, choice: Choice, chosen: &Start, cx: &mut Context<Self>) -> Div {
        let (title, help) = match choice {
            Choice::FirstTab => ("First tab", "It is always there and doesn't close."),
            _ => ("New tab", "What a new tab shows."),
        };
        let (icon, name) = place(chosen);
        let button = Button::new(title)
            .accessibility_label(format!("{title}: {name}"))
            .child(octicon(icon, cx.palette().fg_muted))
            .child(div().max_w(px(280.)).truncate().child(name));
        self.choice_row(choice, title, help, button, cx)
    }

    fn choice_row(
        &self,
        choice: Choice,
        title: &'static str,
        help: &'static str,
        button: Button,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_open = move |this: &Self| this.open.as_ref().is_some_and(|(open, _)| *open == choice);
        let menu = self.open.as_ref().filter(|(open, _)| *open == choice).map(|(_, menu)| menu.clone());
        let button =
            button.dropdown_caret(true).selected(menu.is_some()).on_click(cx.listener(move |this, _, window, cx| {
                // The same press closed it.
                if !take(&mut this.was_open) {
                    this.show_choice(choice, window, cx);
                }
            }));
        let menu = menu.map(|menu| {
            let menu = anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(menu);
            div().absolute().top(px(36.)).right_0().child(deferred(menu).with_priority(1))
        });
        let button = div()
            .relative()
            .flex_none()
            .capture_any_mouse_down(cx.listener(move |this, _, _, _| this.was_open = is_open(this)))
            .child(button)
            .children(menu);
        hstack(16.).child(label(title, help, false, cx).flex_1().min_w_0()).child(button)
    }

    pub(super) fn show_choice(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let settings = hub(cx).read(cx).settings.clone();
        let menu: AnyView = match choice {
            Choice::LightTheme | Choice::DarkTheme => {
                let dark = choice == Choice::DarkTheme;
                let chosen = theme::choose(if dark { &settings.theme.dark } else { &settings.theme.light }, dark);
                let menu = cx.new(|cx| ThemeMenu::new(chosen, dark, cx));
                cx.subscribe_in(&menu, window, move |this, _, event: &ThemeEvent, window, cx| {
                    match event {
                        ThemeEvent::Pointed(theme) => {
                            this.trying.theme = Some(*theme);
                            return cx.notify();
                        }
                        ThemeEvent::Chosen(id) => {
                            this.trying.side = Some(dark);
                            set(&choice.key(), *id, cx);
                        }
                        ThemeEvent::Closed => {}
                    }
                    this.close_choice(window, cx);
                })
                .detach();
                self.trying.theme = Some(chosen);
                menu.focus_handle(cx).focus(window, cx);
                menu.into()
            }
            Choice::FirstTab | Choice::NewTab => {
                let first = choice == Choice::FirstTab;
                let (chosen, title) = match first {
                    true => (settings.tabs.first, "First tab"),
                    false => (settings.tabs.new, "New tab"),
                };
                let hub = hub(cx).read(cx);
                let account = hub.main_account().map_or(0, |a| a.id);
                let own = hub.my_repos(account).unwrap_or_default();
                // Those the user has, then those they have been to.
                let known = hub.store.known_repos(account).unwrap_or_default();
                let items = starts(&chosen, own.iter().map(|repo| repo.full_name.clone()).chain(known));
                let selected = vec![chosen.id().to_string()];
                let before = selected.clone();
                let menu = cx.new(|cx| Picker::new(title, "Find a place", false, items, selected, window, cx));
                cx.subscribe_in(&menu, window, move |this, _, event: &PickerEvent, window, cx| {
                    this.close_choice(window, cx);
                    if let PickerEvent::Close(chosen) = event
                        && *chosen != before
                        && let Some(id) = chosen.first()
                    {
                        set(&choice.key(), id.as_str(), cx);
                    }
                })
                .detach();
                menu.into()
            }
        };
        self.open = Some((choice, menu));
        cx.notify();
    }

    fn close_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        self.trying.theme = None;
        self.focus.focus(window, cx);
        cx.notify();
    }
}

/// The repositories to choose from, for when the menu opens.
pub fn ask_repos(cx: &App) {
    let hub = hub(cx).read(cx);
    if let Some(account) = hub.main_account() {
        hub.engine.want(account.id, sync::profile::my_repos(), Priority::Now, 3600);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_repository_is_offered_once() {
        let repos = ["acme/rocket", "Acme/Rocket", "acme/moon"].map(String::from);
        let chosen = Start::Repository("rust-lang/rust".into());
        let ids: Vec<_> = starts(&chosen, repos.into_iter()).into_iter().map(|item| item.id).collect();
        let places = ["inbox", "home", "pull_requests", "issues", "profile"];
        assert_eq!(ids[..5], places);
        assert_eq!(ids[5..], ["rust-lang/rust", "acme/rocket", "acme/moon"]);
        assert_eq!(starts(&Start::Home, std::iter::empty()).len(), 5);
    }

    #[test]
    fn a_color_can_be_typed_without_its_sign() {
        assert_eq!(typed("8957e5"), Some(Accent::Own(0x8957_e5ff)));
        assert_eq!((typed("#85e"), typed("teal")), (Some(Accent::Own(0x8855_eeff)), Some(Accent::Teal)));
        assert_eq!((typed("mauve"), typed("")), (None, None));
    }
}
