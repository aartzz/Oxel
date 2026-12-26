//! The menu that slides in from the left, as behind the three lines on github.com.

use std::time::Duration;

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, color, emblem, octicon};
use views::{GistTab, ProfileTab, Route, hub, picture};

const WIDTH: f32 = 320.;
const REPOS: usize = 12;

gpui_kit::actions!(menu, [Dismiss]);

pub(crate) fn keys() -> Vec<views::keys::Key> {
    use views::keys::key;
    vec![key("escape", Dismiss, Some("SideMenu"), "Dismiss menu", "Menu")]
}

pub struct SideMenu {
    unread: usize,
    focus: FocusHandle,
}

pub enum MenuEvent {
    Close,
    /// Whether to open it in the background.
    Go(Route, bool),
}

impl EventEmitter<MenuEvent> for SideMenu {}

impl SideMenu {
    pub fn new(unread: usize, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.observe(&hub, |_, _, cx| cx.notify()).detach();
        Self { unread, focus: cx.focus_handle() }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    fn row(
        &self,
        id: SharedString,
        icon: AnyElement,
        text: String,
        to: Route,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = cx.palette();
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(text.clone())
            .h(px(32.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
                cx.emit(MenuEvent::Go(to.clone(), e.modifiers().secondary(cx)));
            }))
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(text))
    }
}

impl Render for SideMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let hub = hub(cx).read(cx);
        let main = hub.main_account().cloned();
        let (account, login) = main.map(|a| (a.id, a.login)).unwrap_or_default();
        let repos = hub.my_repos(account).unwrap_or_default();
        let places = [
            (Octicon::Home, "Home", Route::Home),
            (Octicon::IssueOpened, "Issues", Route::Issues(views::MY_ISSUES.into())),
            (Octicon::GitPullRequest, "Pull requests", Route::Pulls(views::MY_PULLS.into())),
            (Octicon::Inbox, "Inbox", Route::Inbox),
            (Octicon::Telescope, "Explore", Route::Explore),
            (Octicon::Search, "Search code", Route::CodeSearch { repo: None, query: String::new() }),
            (Octicon::Agent, "Agents", Route::Agents { repo: None }),
            (Octicon::Codespaces, "Codespaces", Route::Codespaces),
            (Octicon::CodeSquare, "Gists", Route::Gists { login: String::new(), tab: GistTab::All }),
            (Octicon::Pencil, "Drafts", Route::Drafts),
            (Octicon::Clock, "Waiting to be sent", Route::Waiting),
            (Octicon::History, "History", Route::History),
            (Octicon::Shield, "Security alerts", Route::MyAlerts),
            (Octicon::Megaphone, "Advisory database", Route::Advisories { query: String::new() }),
            (Octicon::DeviceDesktop, "Local repositories", Route::Clones),
            (Octicon::Question, "Help", Route::Help(views::HelpTopic::Help)),
        ];
        let unread = self.unread;
        let places = places.map(|(icon, name, to)| {
            let icon = octicon(icon, p.fg_muted).into_any_element();
            let count = (name == "Inbox" && unread > 0)
                .then(|| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(unread.to_string()));
            self.row(name.into(), icon, name.into(), to, cx).children(count)
        });
        let any = !repos.is_empty();
        let repos: Vec<_> = repos
            .iter()
            .take(REPOS)
            .map(|repo| {
                let icon = picture(account, &repo.owner.avatar_url, 16., 4., cx);
                let to = Route::Repo(repo.full_name.clone());
                self.row(repo.full_name.clone().into(), icon, repo.full_name.clone(), to, cx)
            })
            .collect();
        let all = Route::Profile { login, tab: ProfileTab::Repositories };
        let icon = octicon(Octicon::Repo, p.fg_muted).into_any_element();
        let all = self.row("all".into(), icon, "All your repositories".into(), all, cx);
        let close = div()
            .id("close-menu")
            .role(Role::Button)
            .aria_label("Close menu")
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(MenuEvent::Close)))
            .child(octicon(Octicon::X, p.fg_muted));
        let line = || div().h(px(1.)).my(px(8.)).mx(px(8.)).flex_none().bg(color(p.border_muted));
        let panel = div()
            .id("side-menu")
            .role(Role::Menu)
            .aria_label("Menu")
            .key_context("SideMenu")
            .track_focus(&self.focus)
            .occlude()
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(MenuEvent::Close)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(MenuEvent::Close)))
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .bg(color(p.overlay_bg))
            .border_r_1()
            .border_color(color(p.overlay_border))
            .rounded_r(px(12.))
            .shadow_lg()
            .text_size(px(14.))
            .child(
                // Below the window's own buttons, which stay where they are.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px(px(16.))
                    .pt(px(super::tabs::HEIGHT + 8.))
                    .pb(px(8.))
                    .child(emblem(32., cx))
                    .child(close),
            )
            .child(
                div()
                    .id("side-menu-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(16.))
                    .children(places)
                    .when(any, |d| {
                        let heading = div().px(px(8.)).pb(px(4.)).text_size(px(12.));
                        let heading = heading.font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_muted));
                        d.child(line()).child(heading.child("Repositories")).children(repos).child(all)
                    }),
            );
        div().absolute().inset_0().bg(color(p.overlay_backdrop_bg)).child(panel.with_animation(
            "slide",
            Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
            |panel, t| panel.left(px(-WIDTH * (1. - t))),
        ))
    }
}
