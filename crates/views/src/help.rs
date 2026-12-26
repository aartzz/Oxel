//! Pages about Oxel itself: a welcome after the first sign-in, help, and the libraries that are in it.

use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, emblem, octicon};

use crate::{
    AppSettings, Page, Route,
    bits::{gutter, heading, hstack, strong, subheading, vstack},
    hub,
    keys::shortcut_for,
};

/// Made by `tools/libraries.py`: name, version, license and address, with tabs between them.
const LIBRARIES: &str = include_str!("../../../assets/libraries.txt");
const WIDTH: f32 = 760.;
const ROW: f32 = 28.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum HelpTopic {
    Welcome,
    #[default]
    Help,
    Libraries,
}

impl HelpTopic {
    pub fn title(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome to Oxel",
            Self::Help => "Help",
            Self::Libraries => "Libraries in Oxel",
        }
    }
}

/// Actions worth knowing first. What they are bound to can be changed, so the keys are looked up.
const KEYS: &[(&str, &str)] = &[
    ("oxel::TogglePalette", "Go anywhere and do anything: the command palette"),
    ("oxel::NewTab", "New tab"),
    ("oxel::ReopenTab", "Open the closed tab again"),
    ("oxel::GoToInbox", "Go to the inbox"),
    ("oxel::KeyboardShortcuts", "All shortcuts of the page you're on"),
];

const SEARCH: &[(&str, &str)] = &[
    ("is:open", "Also closed, merged, draft, unread, issue or pr"),
    ("author:ada", "Written by someone. @me is you"),
    ("label:bug", "With a label. Quotes hold several words together: label:\"good first issue\""),
    ("review-requested:@me", "Waiting for your review"),
    ("repo:acme/rocket", "In one repository. org:acme is a whole organization"),
    ("-label:wontfix", "A minus leaves something out"),
    ("(label:a OR label:b) no:assignee", "Brackets, AND and OR, in lists of issues and pull requests"),
    ("sort:updated-desc", "The order"),
];

const BROWSER: &[(&str, &str)] = &[
    ("Passwords, two-factor, passkeys, payments", "They belong on github.com, and GitHub has no API for them"),
    ("Pinning, achievements, polls", "No API"),
    ("Codespaces and github.dev", "They are editors in a browser"),
    ("Pages of an organization that blocks Oxel", "Its owners decide which apps may read it. The page says so"),
];

/// What the user just agreed to on github.com.
const PERMISSIONS: &[(&str, &str)] = &[
    ("Repositories", "Read and change code, issues and pull requests, private ones too"),
    ("Notifications", "The inbox"),
    ("Organizations, profile", "Read teams and members, and your contributions by name"),
    ("Projects, gists, follows", "Edit boards and gists, and follow people"),
    ("Workflows", "Commit files that GitHub Actions runs"),
];

pub struct HelpPage {
    topic: HelpTopic,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

fn library(line: &str) -> Option<[&str; 4]> {
    let mut parts = line.split('\t');
    Some([parts.next()?, parts.next()?, parts.next()?, parts.next()?])
}

/// Two columns: something in the code font, and what it means.
fn table<'a>(rows: impl IntoIterator<Item = (String, &'a str)>, code: bool, cx: &App) -> Div {
    let p = cx.palette();
    let font = cx.look().code_font.clone();
    vstack(8.).children(rows.into_iter().map(|(left, right)| {
        hstack(16.)
            .items_start()
            .child(
                div()
                    .w(px(270.))
                    .flex_none()
                    .when(code, |d| d.font_family(font.clone()).text_size(px(12.)))
                    .child(left),
            )
            .child(div().flex_1().min_w_0().text_color(color(p.fg_muted)).child(right.to_string()))
    }))
}

fn go(id: &'static str, label: &'static str, route: Route) -> Button {
    Button::new(id).label(label).on_click(move |e, _, cx| {
        let account = hub(cx).read(cx).main_account().map_or(0, |a| a.id);
        let (route, background) = (route.clone(), e.modifiers().secondary(cx));
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
    })
}

impl HelpPage {
    pub fn new(topic: HelpTopic, cx: &mut Context<Self>) -> Self {
        // The welcome shows what is chosen right now.
        cx.observe(&hub(cx).clone(), |_, _, cx| cx.notify()).detach();
        Self { topic, focus: cx.focus_handle(), scroll: ScrollHandle::new() }
    }

    fn welcome(&self, cx: &App) -> Vec<Div> {
        let p = cx.palette();
        let step = |icon: Octicon, title: &'static str, about: &'static str| {
            vstack(12.).p(px(16.)).rounded(px(6.)).border_1().border_color(color(p.border_default)).child(
                hstack(12.).items_start().child(octicon(icon, p.fg_muted).mt(px(3.))).child(
                    vstack(2.)
                        .flex_1()
                        .min_w_0()
                        .child(strong(title))
                        .child(div().text_color(color(p.fg_muted)).child(about)),
                ),
            )
        };
        let palette = shortcut_for("oxel::TogglePalette", cx).unwrap_or_default();
        vec![
            hstack(16.).child(emblem(56., cx)).child(heading("Welcome to Oxel")),
            step(Octicon::Paintbrush, "Choose how it looks", "Everything else about it is in the settings.")
                .children(crate::settings_page::looks(cx)),
            step(
                Octicon::DeviceDesktop,
                "Find your clones",
                "Oxel can commit, push, rebase and more in the repositories on your computer. Add the folder that has \
                 them, or clone one.",
            )
            .child(hstack(0.).child(go("welcome-clones", "Local repositories", Route::Clones))),
            step(
                Octicon::Search,
                "Go anywhere from the keyboard",
                "The command palette finds repositories, people, issues and everything a page can do. A question mark \
                 shows the shortcuts of the page you're on.",
            )
            .when(!palette.is_empty(), |d| d.child(hstack(8.).child(strong(palette)))),
            step(
                Octicon::Shield,
                "What Oxel may do",
                "It uses its permissions only for what you do in it. Your sign-in stays on this computer, and nothing \
                 goes anywhere but to GitHub.",
            )
            .child(table(PERMISSIONS.iter().map(|(what, why)| (what.to_string(), *why)), false, cx)),
            hstack(8.).child(go("welcome-done", "Start with the inbox", Route::Inbox).primary()).child(go(
                "welcome-help",
                "Help",
                Route::Help(HelpTopic::Help),
            )),
        ]
    }

    fn help(&self, cx: &App) -> Vec<Div> {
        let p = cx.palette();
        let part = |title: &'static str| vstack(12.).child(subheading(title));
        let text = |text: &'static str| div().text_color(color(p.fg_muted)).child(text);
        let keys = KEYS.iter().filter_map(|(action, what)| Some((shortcut_for(action, cx)?, *what)));
        let plain = |rows: &'static [(&str, &str)]| rows.iter().map(|(left, right)| (left.to_string(), *right));
        let file = hub(cx).read(cx).settings_file.path().display().to_string();
        let cache = hub(cx).read(cx).engine.home().display().to_string();
        vec![
            heading("Help"),
            part("Keys")
                .child(table(keys, false, cx))
                .child(hstack(0.).child(go(
                    "help-keys",
                    "See and change all shortcuts",
                    Route::Settings(AppSettings::Shortcuts),
                ))),
            part("Search words")
                .child(text("They work in lists, in the palette and in the filter of the inbox, together with any words."))
                .child(table(plain(SEARCH), true, cx)),
            part("Rules for the inbox")
                .child(text(
                    "A rule archives, mutes, snoozes, highlights or groups what arrives, for example: mute everything \
                     in rust-lang/* that you only get because you're subscribed, or put releases in a group of their own.",
                ))
                .child(hstack(0.).child(go("help-rules", "Inbox rules", Route::InboxRules))),
            part("Without a connection")
                .child(text(
                    "Every page you opened stays readable. Comments and reviews that you write offline wait until you \
                     say so. Repositories can be kept whole in Settings, under Storage.",
                ))
                .child(
                    hstack(8.)
                        .child(go("help-storage", "Storage", Route::Settings(AppSettings::Storage)))
                        .child(go("help-waiting", "Waiting to be sent", Route::Waiting)),
                ),
            part("Where things are").child(table(
                [
                    (file, "Your settings. Oxel follows changes to the file at once"),
                    (cache, "The cache, drafts and log. Oxel never sends any of it anywhere but to GitHub"),
                ],
                true,
                cx,
            )),
            part("What opens in the browser").child(table(plain(BROWSER), false, cx)),
            part("Something is wrong?")
                .child(text("Diagnostics writes a report without private details, which you see before it's sent."))
                .child(
                    hstack(8.)
                        .child(go("help-diagnostics", "Diagnostics", Route::Settings(AppSettings::Diagnostics)))
                        .child(go("help-libraries", "Libraries in Oxel", Route::Help(HelpTopic::Libraries))),
                ),
            part("About").child(text(
                "Oxel is free software under the GNU General Public License, version 3 or later. It isn't made by or \
                 affiliated with GitHub. The colors and icons come from GitHub's Primer, under the MIT license.",
            )),
        ]
    }
}

fn library_row(i: usize, cx: &App) -> AnyElement {
    let p = cx.palette();
    let Some([name, version, license, home]) = LIBRARIES.lines().nth(i).and_then(library) else {
        return div().into_any_element();
    };
    let home = home.to_string();
    hstack(12.)
        .h(px(ROW))
        .child(
            div()
                .id(("library", i))
                .w(px(300.))
                .flex_none()
                .truncate()
                .when(home.starts_with("https://"), |d| {
                    d.role(Role::Link)
                        .aria_label(name.to_string())
                        .cursor_pointer()
                        .text_color(color(p.fg_accent))
                        .hover(|s| s.underline())
                        .on_click(move |_, _, cx| cx.open_url(&home))
                })
                .child(name.to_string()),
        )
        .child(div().w(px(100.)).flex_none().truncate().text_color(color(p.fg_muted)).child(version.to_string()))
        .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(license.to_string()))
        .into_any_element()
}

impl Focusable for HelpPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for HelpPage {
    fn title(&self, _: &App) -> SharedString {
        self.topic.title().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Question, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Help(self.topic))
    }
}

impl Render for HelpPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let side = gutter(window);
        let column = || div().w_full().max_w(px(WIDTH) + side * 2.).mx_auto().px(side);
        let page = div().id("help-page").track_focus(&self.focus).size_full().bg(color(p.bg_default));
        if self.topic == HelpTopic::Libraries {
            let count = LIBRARIES.lines().count();
            let rows =
                uniform_list("libraries", count, |range, _, cx| range.map(|i| library_row(i, cx)).collect::<Vec<_>>());
            let about = format!("{count} libraries by others are part of Oxel, each under its own license. Thank you.");
            return page.child(
                column()
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .py(px(24.))
                    .child(heading(self.topic.title()))
                    .child(div().text_color(color(p.fg_muted)).child(about))
                    .child(rows.flex_1().min_h_0()),
            );
        }
        let parts = if self.topic == HelpTopic::Welcome { self.welcome(cx) } else { self.help(cx) };
        page.overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(column().py(px(24.)).child(vstack(28.).children(parts)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn every_library_has_a_name_and_a_license() {
        assert!(LIBRARIES.lines().count() > 300);
        for line in LIBRARIES.lines() {
            let [name, version, license, _] = library(line).unwrap_or_else(|| panic!("{line:?}"));
            assert!(!name.is_empty() && !version.is_empty() && !license.is_empty(), "{line:?}");
        }
    }

    #[gpui_kit::test]
    fn all_topics_draw(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        for topic in [HelpTopic::Welcome, HelpTopic::Help, HelpTopic::Libraries] {
            let page = crate::code::testing::Opened::new(cx, move |_, cx| HelpPage::new(topic, cx));
            cx.run_until_parked();
            page.update(cx, |this, _, _| assert_eq!(this.route(), Some(Route::Help(topic))));
        }
    }
}
