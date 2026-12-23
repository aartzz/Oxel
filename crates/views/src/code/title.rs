//! What is at the top of a repository's main page: its name, and Watch, Fork and Star.

use gpui_kit::{prelude::*, *};
use sync::{Action, Watching};
use ui::{ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, Selectable, Sizable, color};

use super::format_count;
use crate::{
    How, Route,
    bits::{counter, hstack, leads_to, tag},
    hub, picture,
};

fn act(account: u64, action: Action, cx: &App) {
    // If it can't even be written down, there is nothing better to do than to leave it as it was.
    let _ = hub(cx).read(cx).engine.act(account, action);
}

fn clone_button(repo: &str, cx: &App) -> Button {
    if let Some(path) = hub(cx).read(cx).clone_of(repo).map(|c| c.path.clone()) {
        let open = Button::new("open-clone").small().icon(Octicon::DeviceDesktop).label("Open clone");
        return open.on_click(move |_, _, cx| {
            let route = Route::Local { path: path.clone() };
            hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Tab, 0, route, cx));
        });
    }
    let url = format!("https://github.com/{repo}.git");
    Button::new("clone").small().icon(Octicon::RepoClone).label("Clone…").on_click(move |_, _, cx| {
        let url = url.clone();
        hub(cx).clone().update(cx, |hub, cx| {
            hub.clone_prefill = Some(url);
            hub.open_as(How::Tab, 0, Route::Clones, cx);
        });
    })
}

/// The owner's picture, the name, and the buttons on the right, as on github.com.
pub fn repo_title(account: u64, repo: &str, cx: &App) -> AnyElement {
    let p = cx.palette();
    let name = repo.split('/').next_back().unwrap_or(repo).to_string();
    let head = hub(cx).read(cx).repo_head(account, repo);
    let title = div().text_size(px(20.)).line_height(px(32.)).font_weight(FontWeight::SEMIBOLD).truncate();
    let row = hstack(8.).flex_none().px(px(20.)).pt(px(16.)).pb(px(8.));
    let Some(head) = head else {
        return row.child(title.child(name)).into_any_element();
    };
    let kind = match (head.is_private, head.is_archived) {
        (false, false) => "Public",
        (true, false) => "Private",
        (false, true) => "Public archive",
        (true, true) => "Private archive",
    };
    let tint =
        if head.is_archived { (p.fg_attention, p.border_attention_muted) } else { (p.fg_muted, p.border_default) };
    let parent = head.parent.as_ref().filter(|_| head.is_fork).map(|parent| {
        let from = parent.name_with_owner.clone();
        let link = div().id("parent").aria_label(from.clone()).hover(|s| s.underline());
        let link = leads_to(link, account, Route::Repo(from.clone())).child(from);
        let line = hstack(4.).flex_none().text_size(px(12.)).text_color(color(p.fg_muted));
        line.child("forked from").child(link)
    });

    let small = |id, icon, label: &'static str, count: u64, says: String| {
        Button::new(id)
            .small()
            .icon(icon)
            .label(label)
            .child(counter(format_count(count), p))
            .accessibility_label(format!("{says}, {count} so far"))
    };
    let watching = head.viewer_subscription.clone().unwrap_or_default();
    let (icon, label) = match watching.as_str() {
        "SUBSCRIBED" => (Octicon::Eye, "Unwatch"),
        "IGNORED" => (Octicon::BellSlash, "Ignoring"),
        _ => (Octicon::Eye, "Watch"),
    };
    let watch = small("watch", icon, label, head.watchers.total_count, label.into());
    let name_for_menu = repo.to_string();
    let watch = watch.dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
        let choices = [
            (Watching::Unsubscribed, "Participating and @mentions"),
            (Watching::Subscribed, "All activity"),
            (Watching::Ignored, "Ignore"),
        ];
        menu = menu.label("Notifications");
        for (choice, text) in choices {
            let repo = name_for_menu.clone();
            let item = PopupMenuItem::new(text).checked(choice.name() == watching);
            menu = menu.item(item.on_click(move |_, _, cx| {
                act(account, Action::Watch { repo: repo.clone(), watching: choice }, cx);
            }));
        }
        menu
    });
    let forks = format!("https://github.com/{repo}/fork");
    let fork = small("fork", Octicon::RepoForked, "Fork", head.fork_count, "Fork on github.com".into())
        .tooltip("Fork on github.com")
        .on_click(move |_, _, cx| cx.open_url(&forks));
    let starred = head.viewer_has_starred;
    let (icon, label) = if starred { (Octicon::StarFill, "Starred") } else { (Octicon::Star, "Star") };
    let name_to_star = repo.to_string();
    let star =
        small("star", icon, label, head.stargazer_count, label.into()).selected(starred).on_click(move |_, _, cx| {
            act(account, Action::Star { repo: name_to_star.clone(), starred: !starred }, cx);
        });
    row.child(picture(account, &head.owner.avatar_url, 24., 6., cx))
        .child(title.child(name))
        .child(tag(kind, tint.0, tint.1))
        .children(parent)
        .child(div().flex_1())
        .child(clone_button(repo, cx))
        .child(watch)
        .child(fork)
        .child(star)
        .into_any_element()
}

/// A row above what a page shows, as wide as that, so the two line up.
fn above(width: f32, row: Div) -> Div {
    div().flex_none().w_full().px(px(20.)).pt(px(20.)).pb(px(4.)).child(row.w_full().max_w(px(width)).mx_auto())
}

/// The name of a page inside a repository, and a word on what it shows.
pub fn page_heading(text: impl Into<SharedString>, about: impl Into<SharedString>, width: f32, cx: &App) -> Div {
    let about = div().min_w_0().truncate().text_color(color(cx.palette().fg_muted)).child(about.into());
    let title = div().flex_none().text_size(px(24.)).line_height(px(32.)).child(text.into());
    above(width, hstack(12.).items_baseline().child(title).child(about))
}

/// Releases and tags are two sides of one page on github.com.
pub fn releases_or_tags(account: u64, repo: &str, tags: bool) -> Div {
    let one = |id: &'static str, icon, label: &'static str, on: bool, route: Route| {
        let button = Button::new(id).icon(icon).label(label).when(!on, ButtonVariants::ghost);
        button.selected(on).on_click(move |e, _, cx| {
            let (route, background) = (route.clone(), e.modifiers().platform);
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        })
    };
    let releases = one("releases", Octicon::Package, "Releases", !tags, Route::Releases(repo.into()));
    above(
        if tags { 960. } else { 940. },
        hstack(4.).child(releases).child(one("tags", Octicon::Tag, "Tags", tags, Route::Tags(repo.into()))),
    )
}
