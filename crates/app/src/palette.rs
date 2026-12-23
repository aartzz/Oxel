//! Cmd-K: jump to any pull request, issue, repository or action, from the cache.

use gpui_kit::{component::IndexPath, prelude::*, *};
use store::{Item, ItemState};
use ui::{ActiveLook, Command, CommandGroup, CommandItem, CommandState, Octicon, color, octicon};
use views::{Route, hub};

use crate::workspace::*;

/// What picking a row does.
enum Pick {
    Go(Route),
    Run(Box<dyn Action>),
}

pub struct Palette {
    state: Entity<CommandState>,
    /// One list per group, in the order they are drawn.
    groups: Vec<(SharedString, Vec<(CommandItem, Pick)>)>,
}

pub enum PaletteEvent {
    Close,
    Go(Route),
    Run(Box<dyn Action>),
}

impl EventEmitter<PaletteEvent> for Palette {}

fn actions() -> Vec<(&'static str, Octicon, Pick)> {
    vec![
        ("Go to inbox", Octicon::Inbox, Pick::Run(Box::new(GoToInbox))),
        ("My pull requests", Octicon::GitPullRequest, Pick::Go(Route::Pulls(views::MY_PULLS.into()))),
        (
            "Pull requests waiting for my review",
            Octicon::Eye,
            Pick::Go(Route::Pulls("is:open review-requested:@me".into())),
        ),
        ("Issues assigned to me", Octicon::IssueOpened, Pick::Go(Route::Issues(views::MY_ISSUES.into()))),
        ("Settings", Octicon::Gear, Pick::Go(Route::Settings)),
        ("Copy link to this page", Octicon::Link, Pick::Run(Box::new(CopyLink))),
        ("Open this page in the browser", Octicon::LinkExternal, Pick::Run(Box::new(OpenInBrowser))),
        ("Reopen closed tab", Octicon::History, Pick::Run(Box::new(ReopenTab))),
        ("Add account", Octicon::PersonAdd, Pick::Run(Box::new(AddAccount))),
    ]
}

fn icon(item: &Item, p: &ui::Palette) -> (Octicon, u32) {
    match (item.is_pr, item.state) {
        (true, ItemState::Merged) => (Octicon::GitMerge, p.fg_done),
        (true, ItemState::Closed) => (Octicon::GitPullRequestClosed, p.fg_closed),
        (true, ItemState::Draft) => (Octicon::GitPullRequestDraft, p.fg_muted),
        (true, _) => (Octicon::GitPullRequest, p.fg_open),
        (false, ItemState::Closed) => (Octicon::IssueClosed, p.fg_done),
        (false, ItemState::NotPlanned) => (Octicon::Skip, p.fg_muted),
        (false, _) => (Octicon::IssueOpened, p.fg_open),
    }
}

fn row(icon: Octicon, tint: u32, text: SharedString, detail: SharedString) -> CommandItem {
    CommandItem::new().label(text.clone()).child(move |_, cx| {
        let p = cx.palette();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(octicon(icon, tint))
            .child(div().flex_1().min_w_0().truncate().child(text.clone()))
            .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(detail.clone()))
    })
}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let mut this = Self { state, groups: vec![] };
        this.search("", cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.state.clone().update(cx, |state, cx| state.focus(window, cx));
    }

    fn search(&mut self, text: &str, cx: &mut Context<Self>) {
        let p = cx.palette();
        let words: Vec<String> = text.to_lowercase().split_whitespace().map(str::to_string).collect();
        let fits = |name: &str| words.iter().all(|w| name.to_lowercase().contains(w));
        let hub = hub(cx).read(cx);
        let account = hub.main_account().map(|a| a.id);
        let mut groups = vec![];

        // An address, or `owner/repo#123`, goes straight there.
        let short = text.trim().split_once('#').and_then(|(repo, n)| {
            let number = n.parse().ok()?;
            (repo.split('/').count() == 2).then(|| Route::Issue { repo: repo.into(), number })
        });
        if let Some(route) = Route::from_url(text).or(short) {
            let label = format!("Open {}", route.title());
            groups.push((
                "Go to".into(),
                vec![(row(route.icon(), p.fg_muted, label.into(), "".into()), Pick::Go(route))],
            ));
        }
        let items = account.and_then(|a| hub.store.find_items(a, text, 30).ok()).unwrap_or_default();
        let limit = if words.is_empty() { 6 } else { 30 };
        let items: Vec<_> = items
            .into_iter()
            .take(limit)
            .map(|i| {
                let (glyph, tint) = icon(&i, p);
                let route = if i.is_pr {
                    Route::Pull { repo: i.repo.clone(), number: i.number }
                } else {
                    Route::Issue { repo: i.repo.clone(), number: i.number }
                };
                let detail = format!("{} #{}", i.repo, i.number);
                (row(glyph, tint, i.title.into(), detail.into()), Pick::Go(route))
            })
            .collect();
        let repos = account.and_then(|a| hub.store.known_repos(a).ok()).unwrap_or_default();
        let repos: Vec<_> = repos
            .into_iter()
            .filter(|r| fits(r))
            .take(if words.is_empty() { 4 } else { 10 })
            .map(|r| {
                let route = Route::Pulls(format!("repo:{r} is:open"));
                (row(Octicon::Repo, p.fg_muted, r.into(), "Pull requests".into()), Pick::Go(route))
            })
            .collect();
        let acts: Vec<_> = actions()
            .into_iter()
            .filter(|(name, ..)| fits(name))
            .map(|(name, icon, pick)| (row(icon, p.fg_muted, name.into(), "".into()), pick))
            .collect();
        // Typing the start of an action's name means the action, not a pull request that
        // happens to contain the word.
        let typed = text.trim().to_lowercase();
        let named = !typed.is_empty() && actions().iter().any(|(name, ..)| name.to_lowercase().starts_with(&typed));
        let items = (if words.is_empty() { "Recent" } else { "Pull requests and issues" }.into(), items);
        let acts = ("Actions".into(), acts);
        groups.extend(if named { [acts, items] } else { [items, acts] });
        groups.push(("Repositories".into(), repos));
        groups.retain(|(_, rows): &(SharedString, Vec<_>)| !rows.is_empty());
        self.groups = groups;
        cx.notify();
    }

    fn confirm(&mut self, at: IndexPath, cx: &mut Context<Self>) {
        let Some((_, rows)) = self.groups.get(at.section) else { return };
        let Some((_, pick)) = rows.get(at.row) else { return };
        cx.emit(match pick {
            Pick::Go(route) => PaletteEvent::Go(route.clone()),
            Pick::Run(action) => PaletteEvent::Run(action.boxed_clone()),
        });
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let view = cx.weak_entity();
        let (query, confirm, cancel) = (view.clone(), view.clone(), view);
        let mut command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .placeholder("Search pull requests, issues, repositories and actions")
            .aria_label("Command palette")
            .rounded(px(11.))
            .max_h(px(440.))
            .on_query(move |text, _, cx| {
                let _ = query.update(cx, |this, cx| this.search(text, cx));
            })
            .on_confirm(move |at, _, cx| {
                let _ = confirm.update(cx, |this, cx| this.confirm(at, cx));
            })
            .on_cancel(move |_, cx| {
                let _ = cancel.update(cx, |_, cx| cx.emit(PaletteEvent::Close));
            })
            .empty(|_, _, _| div().p(px(24.)).text_center().child("Nothing in the cache matches that."));
        for (name, rows) in &self.groups {
            command =
                command.group(CommandGroup::new().label(name.clone()).items(rows.iter().map(|(item, _)| item.clone())));
        }
        div()
            .id("palette")
            .occlude()
            .w(px(640.))
            .rounded(px(12.))
            .overflow_hidden()
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Close)))
            .child(command)
    }
}
