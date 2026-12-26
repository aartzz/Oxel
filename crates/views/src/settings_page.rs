//! Settings, written to the settings file.
//!
//! A section is one module here and one entry in [`AppSettings`]. Its rows come from `rows`. To
//! add one, start with the entry: the compiler then asks for the rest.

mod access;
mod account;
mod advanced;
mod alerts;
mod appearance;
mod diagnostics;
mod fonts;
mod general;
mod git;
mod inbox;
mod preview;
mod pulls;
mod rows;
mod shortcuts;
mod storage;
mod themes;
mod usage;

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, color};

use crate::{
    Page, Route, SettingsChanged,
    bits::vstack,
    hub,
    insights::{Entry, beside},
    route::AppSettings,
};

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    let mut keys = themes::keys();
    keys.extend(fonts::keys());
    keys
}

fn icon(section: AppSettings) -> Octicon {
    match section {
        AppSettings::General => Octicon::Gear,
        AppSettings::Account => Octicon::Person,
        AppSettings::Usage => Octicon::Meter,
        AppSettings::Appearance => Octicon::Paintbrush,
        AppSettings::Shortcuts => Octicon::CommandPalette,
        AppSettings::Inbox => Octicon::Inbox,
        AppSettings::Alerts => Octicon::Bell,
        AppSettings::PullRequests => Octicon::GitPullRequest,
        AppSettings::Git => Octicon::GitBranch,
        AppSettings::Access => Octicon::Key,
        AppSettings::Advanced => Octicon::Sliders,
        AppSettings::Storage => Octicon::Server,
        AppSettings::Diagnostics => Octicon::Pulse,
    }
}

fn make(section: AppSettings, window: &mut Window, cx: &mut App) -> AnyView {
    match section {
        AppSettings::General => cx.new(general::General::new).into(),
        AppSettings::Account => cx.new(|cx| account::Account::new(window, cx)).into(),
        AppSettings::Usage => cx.new(usage::Usage::new).into(),
        AppSettings::Appearance => cx.new(|cx| appearance::Appearance::new(window, cx)).into(),
        AppSettings::Shortcuts => cx.new(|cx| shortcuts::Shortcuts::new(window, cx)).into(),
        AppSettings::Inbox => cx.new(|_| inbox::Inbox).into(),
        AppSettings::Alerts => cx.new(|_| alerts::Alerts).into(),
        AppSettings::PullRequests => cx.new(|_| pulls::PullRequests).into(),
        AppSettings::Git => cx.new(|cx| git::Git::new(window, cx)).into(),
        AppSettings::Access => cx.new(|cx| access::Access::new(window, cx)).into(),
        AppSettings::Advanced => cx.new(|_| advanced::Advanced).into(),
        AppSettings::Storage => cx.new(storage::Storage::new).into(),
        AppSettings::Diagnostics => cx.new(diagnostics::Diagnostics::new).into(),
    }
}

pub struct SettingsPage {
    section: AppSettings,
    /// The sections that were opened so far. They stay, because a field saves what was typed when
    /// it loses the keyboard, and that can be because of going to another section.
    made: Vec<(AppSettings, AnyView)>,
    focus: FocusHandle,
}

impl SettingsPage {
    pub fn new(section: AppSettings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // For every section: drawing this draws the one that's open too. It takes a moment to find
        // gh, to hear who is signed in to it, and whether there is a newer version.
        cx.observe(&hub(cx).clone(), |_, _, cx| cx.notify()).detach();
        cx.subscribe(&hub(cx).clone(), |_, _, _: &SettingsChanged, cx| cx.notify()).detach();
        Self { section, made: vec![(section, make(section, window, cx))], focus: cx.focus_handle() }
    }

    fn show(&mut self, section: AppSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.made.iter().all(|(made, _)| *made != section) {
            self.made.push((section, make(section, window, cx)));
        }
        // Only fields need to stay alive. Ask for fresh limits on the next visit.
        if section != AppSettings::Storage {
            self.made.retain(|(made, _)| *made != AppSettings::Storage);
        }
        if section != AppSettings::Diagnostics {
            self.made.retain(|(made, _)| *made != AppSettings::Diagnostics);
        }
        if section != AppSettings::Usage {
            self.made.retain(|(made, _)| *made != AppSettings::Usage);
        }
        self.section = section;
        // What had the keyboard isn't drawn any more.
        self.focus.focus(window, cx);
        cx.notify();
    }
}

impl Focusable for SettingsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SettingsPage {
    fn title(&self, _: &App) -> SharedString {
        "Settings".into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("Settings · {}", self.section.name()).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Gear, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Settings(self.section))
    }

    fn go(&mut self, route: &Route, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Route::Settings(section) = route else { return false };
        self.show(*section, window, cx);
        true
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = AppSettings::ALL.map(|section| Entry {
            name: section.name(),
            icon: icon(section),
            count: None,
            active: section == self.section,
            route: Route::Settings(section),
        });
        let open = self.made.iter().find(|(made, _)| *made == self.section).map(|(_, view)| view.clone());
        let body = div().size_full().children(open).into_any_element();
        vstack(0.)
            .id("settings-page")
            .track_focus(&self.focus)
            .size_full()
            .pt(px(24.))
            .bg(color(cx.palette().bg_default))
            .child(beside(0, entries.into(), body, window, cx))
    }
}
