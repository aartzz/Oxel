//! Cmd-K: jump to any pull request, issue, repository or action, from the cache.

use gpui_kit::{component::IndexPath, prelude::*, *};
use store::{Item, ItemState};
use ui::{ActiveLook, Command, CommandGroup, CommandItem, CommandState, Octicon, color, octicon};
use views::{GistTab, NamedSymbol, Place, Route, best_symbols, hub, symbols_in_clone, symbols_in_file};

use crate::workspace::*;

/// What to create in a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateKind {
    Issue,
    Pull,
}

impl CreateKind {
    pub fn route(self, repo: String) -> Route {
        match self {
            Self::Issue => Route::NewIssue(repo),
            Self::Pull => Route::NewPull { repo, range: String::new() },
        }
    }
}

/// What picking a row does.
enum Pick {
    Go(Route),
    Run(Box<dyn Action>),
    ChooseRepo(CreateKind),
    FindSymbol,
}

pub struct Palette {
    state: Entity<CommandState>,
    /// When set, the palette is picking a repository to create an issue or pull request in.
    creating: Option<CreateKind>,
    /// The page below the palette, whose symbols can be found.
    here: Option<Place>,
    symbols: Symbols,
    /// One list per group, in the order they are drawn.
    groups: Vec<(SharedString, Vec<(CommandItem, Pick)>)>,
}

/// Going to a symbol, which starts with `$`.
#[derive(Default)]
struct Symbols {
    /// Chosen from the actions, so that no `$` is needed.
    asked: bool,
    /// Whether symbols are listed right now.
    only: bool,
    typed: String,
    /// The symbols of the page's file, once they were asked for.
    file: Option<Vec<NamedSymbol>>,
    clone: Vec<NamedSymbol>,
    reading_file: Option<Task<()>>,
    searching: Option<Task<()>>,
}

pub enum PaletteEvent {
    Close,
    Go(Route),
    Run(Box<dyn Action>),
}

impl EventEmitter<PaletteEvent> for Palette {}

fn actions() -> Vec<(&'static str, Octicon, Pick)> {
    vec![
        ("New issue…", Octicon::IssueOpened, Pick::ChooseRepo(CreateKind::Issue)),
        ("New pull request…", Octicon::GitPullRequest, Pick::ChooseRepo(CreateKind::Pull)),
        ("New repository", Octicon::Repo, Pick::Go(Route::NewRepo { template: None })),
        ("New gist", Octicon::CodeSquare, Pick::Go(Route::NewGist)),
        ("New gist from the clipboard", Octicon::Paste, Pick::Run(Box::new(GistFromClipboard))),
        ("Import a repository", Octicon::RepoPush, Pick::Go(Route::Import)),
        ("Publish a folder…", Octicon::FileDirectory, Pick::Run(Box::new(PublishFolder))),
        ("Go to symbol…", Octicon::CodeSquare, Pick::FindSymbol),
        ("New tab", Octicon::Plus, Pick::Run(Box::new(NewTab))),
        ("Go home", Octicon::Home, Pick::Run(Box::new(GoHome))),
        ("Go to inbox", Octicon::Inbox, Pick::Run(Box::new(GoToInbox))),
        ("My pull requests", Octicon::GitPullRequest, Pick::Go(Route::Pulls(views::MY_PULLS.into()))),
        (
            "Pull requests waiting for my review",
            Octicon::Eye,
            Pick::Go(Route::Pulls(views::review_queue::QUERY.into())),
        ),
        ("Next review", Octicon::Eye, Pick::Run(Box::new(NextReview))),
        ("Issues assigned to me", Octicon::IssueOpened, Pick::Go(Route::Issues(views::MY_ISSUES.into()))),
        ("Agents", Octicon::Agent, Pick::Go(Route::Agents { repo: None })),
        ("Copilot spaces", Octicon::Stack, Pick::Go(Route::Spaces)),
        ("Gists", Octicon::CodeSquare, Pick::Go(Route::Gists { login: String::new(), tab: GistTab::All })),
        ("Inbox rules", Octicon::Filter, Pick::Go(Route::InboxRules)),
        ("Watched repositories", Octicon::Eye, Pick::Go(Route::Watching)),
        ("Drafts", Octicon::Pencil, Pick::Go(Route::Drafts)),
        ("Security alerts", Octicon::Shield, Pick::Go(Route::MyAlerts)),
        ("Advisory database", Octicon::Megaphone, Pick::Go(Route::Advisories { query: String::new() })),
        ("Ask Copilot in the terminal", Octicon::Terminal, Pick::Run(Box::new(AskInTerminal))),
        ("Local repositories", Octicon::DeviceDesktop, Pick::Go(Route::Clones)),
        ("Settings", Octicon::Gear, Pick::Run(Box::new(OpenSettings))),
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
        let mut this = Self { state, creating: None, here: None, symbols: Symbols::default(), groups: vec![] };
        this.search("", cx);
        this
    }

    /// Says which page is below the palette.
    pub fn at(self, place: Place) -> Self {
        Self { here: Some(place), ..self }
    }

    /// Only asks for a repository, to create something in it.
    pub fn choosing(kind: CreateKind, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self { creating: Some(kind), ..Self::new(window, cx) };
        this.search("", cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.state.clone().update(cx, |state, cx| state.focus(window, cx));
    }

    fn search_symbols(&mut self, typed: &str, cx: &mut Context<Self>) {
        self.symbols.typed = typed.trim().to_string();
        let Some(here) = self.here.clone() else { return self.list_symbols(cx) };
        if self.symbols.file.is_none() && self.symbols.reading_file.is_none() {
            self.symbols.reading_file = symbols_in_file(here.account, &here.route, cx).map(|found| {
                cx.spawn(async move |this, cx| {
                    let found = found.await;
                    let _ = this.update(cx, |this, cx| {
                        this.symbols.file = Some(found);
                        this.list_symbols(cx);
                    });
                })
            });
        }
        // A new search ends the one before. What that one found stays until there is something new.
        self.symbols.searching = symbols_in_clone(&here.route, &self.symbols.typed, cx).map(|found| {
            cx.spawn(async move |this, cx| {
                let found = found.await;
                let _ = this.update(cx, |this, cx| {
                    this.symbols.clone = found;
                    this.symbols.searching = None;
                    this.list_symbols(cx);
                });
            })
        });
        self.list_symbols(cx);
    }

    fn list_symbols(&mut self, cx: &mut Context<Self>) {
        if !self.symbols.only {
            return;
        }
        let p = cx.palette();
        let typed = &self.symbols.typed;
        let file = best_symbols(self.symbols.file.as_deref().unwrap_or_default(), typed);
        let mut clone = if typed.is_empty() { vec![] } else { best_symbols(&self.symbols.clone, typed) };
        clone.retain(|symbol| !file.iter().any(|f| f.path == symbol.path));
        let rows = |symbols: Vec<NamedSymbol>, in_file: bool| -> Vec<_> {
            let row = |s: NamedSymbol| {
                let place = if in_file { format!("line {}", s.line) } else { format!("{}:{}", s.path, s.line) };
                let detail = format!("{}  {place}", s.kind.word());
                let glyph = if s.kind.word().is_empty() { Octicon::Hash } else { Octicon::Code };
                (row(glyph, s.tint(p), s.name.into(), detail.trim().to_string().into()), Pick::Go(s.route))
            };
            symbols.into_iter().take(100).map(row).collect()
        };
        self.groups =
            vec![("In this file".into(), rows(file, true)), ("In this repository".into(), rows(clone, false))];
        self.groups.retain(|(_, rows)| !rows.is_empty());
        cx.notify();
    }

    /// What the palette says when it has no rows.
    fn nothing(&self) -> &'static str {
        let has_repo = self.here.as_ref().is_some_and(|here| here.route.section().is_some());
        match () {
            _ if !self.symbols.only => "Nothing in the cache matches that.",
            _ if !has_repo => "Open a file or a repository to go to its symbols.",
            _ if self.symbols.searching.is_some() => "Searching…",
            _ if self.symbols.typed.chars().count() < 2 => "Type at least two letters of a symbol's name.",
            _ => "No symbol here has that name. Others are only found in clones on this Mac.",
        }
    }

    fn search(&mut self, text: &str, cx: &mut Context<Self>) {
        let after = text.trim_start().strip_prefix('$');
        if self.creating.is_none() && (after.is_some() || self.symbols.asked) {
            self.symbols.only = true;
            return self.search_symbols(after.unwrap_or(text), cx);
        }
        self.symbols.only = false;
        self.symbols.searching = None;
        let p = cx.palette();
        let words: Vec<String> = text.to_lowercase().split_whitespace().map(str::to_string).collect();
        let fits = |name: &str| words.iter().all(|w| name.to_lowercase().contains(w));
        let hub = hub(cx).read(cx);
        let account = hub.main_account().map(|a| a.id);
        let mut groups = vec![];

        if let Some(kind) = self.creating {
            let route_for = |repo: String| kind.route(repo);
            let icon = match kind {
                CreateKind::Issue => Octicon::IssueOpened,
                CreateKind::Pull => Octicon::GitPullRequest,
            };
            let repos = account.and_then(|a| hub.store.known_repos(a).ok()).unwrap_or_default();
            let mut rows: Vec<_> = repos
                .into_iter()
                .filter(|r| fits(r))
                .take(20)
                .map(|r| (row(icon, p.fg_open, r.clone().into(), "".into()), Pick::Go(route_for(r))))
                .collect();
            let typed = text.trim();
            if typed.split('/').count() == 2
                && !typed.starts_with('/')
                && !typed.ends_with('/')
                && !rows.iter().any(|(_, pick)| matches!(pick, Pick::Go(r) if r == &route_for(typed.to_string())))
            {
                rows.insert(
                    0,
                    (
                        row(icon, p.fg_open, typed.to_string().into(), "Repository".into()),
                        Pick::Go(route_for(typed.to_string())),
                    ),
                );
            }
            if !rows.is_empty() {
                groups.push(("Choose repository".into(), rows));
            }
            self.groups = groups;
            cx.notify();
            return;
        }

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
                    Route::pull(&i.repo, i.number)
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
                let route = Route::Repo(r.clone());
                (row(Octicon::Repo, p.fg_muted, r.into(), "Repository".into()), Pick::Go(route))
            })
            .collect();
        let clones: Vec<_> = hub
            .clones
            .iter()
            .filter(|c| fits(&c.name) || c.github.as_deref().is_some_and(fits))
            .take(if words.is_empty() { 4 } else { 10 })
            .map(|c| {
                let detail = c.branch.clone().unwrap_or_else(|| c.path.display().to_string());
                (
                    row(Octicon::Repo, p.fg_muted, c.name.clone().into(), detail.into()),
                    Pick::Go(Route::Local { path: c.path.clone() }),
                )
            })
            .collect();
        let acts: Vec<_> = actions()
            .into_iter()
            .filter(|(name, ..)| fits(name))
            .map(|(name, icon, pick)| {
                // The sign that does the same.
                let sign = if matches!(pick, Pick::FindSymbol) { "$" } else { "" };
                (row(icon, p.fg_muted, name.into(), sign.into()), pick)
            })
            .collect();
        // Typing the start of an action's name means the action, not a pull request that
        // happens to contain the word.
        let typed = text.trim().to_lowercase();
        let named = !typed.is_empty() && actions().iter().any(|(name, ..)| name.to_lowercase().starts_with(&typed));
        let items = (if words.is_empty() { "Recent" } else { "Pull requests and issues" }.into(), items);
        let acts = ("Actions".into(), acts);
        groups.extend(if named { [acts, items] } else { [items, acts] });
        groups.push(("Local repositories".into(), clones));
        groups.push(("Repositories".into(), repos));
        // What isn't cached can still be on GitHub.
        let text = text.trim();
        if !text.is_empty() && !groups.iter().any(|(name, _)| name == "Go to") {
            let pulls = format!("Pull requests that match “{text}”");
            let issues = format!("Issues that match “{text}”");
            let code = format!("Code that contains “{text}”");
            // These pages say it themselves.
            let kinds = ["is:pr", "is:issue"];
            let rest: Vec<_> = text.split_whitespace().filter(|w| !kinds.contains(w)).collect();
            let rest = rest.join(" ");
            let mut rows = vec![
                (Octicon::GitPullRequest, pulls, Route::Pulls(rest.clone())),
                (Octicon::IssueOpened, issues, Route::Issues(rest)),
                (Octicon::Code, code, Route::CodeSearch { repo: None, query: text.into() }),
            ];
            // One word can be someone's name.
            let login = text.trim_start_matches('@');
            if !login.is_empty() && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                rows.push((Octicon::Person, format!("Profile of “{login}”"), Route::profile(login)));
            }
            let has = |word: &str| words.iter().any(|w| w == word);
            rows.retain(|(.., route)| match route {
                Route::Pulls(_) => !has("is:issue"),
                Route::Issues(_) => !has("is:pr"),
                _ => !has("is:issue") && !has("is:pr"),
            });
            let rows = rows.into_iter();
            let rows = rows.map(|(icon, text, to)| (row(icon, p.fg_muted, text.into(), "".into()), Pick::Go(to)));
            groups.push(("Search GitHub".into(), rows.collect()));
        }
        groups.retain(|(_, rows): &(SharedString, Vec<_>)| !rows.is_empty());
        self.groups = groups;
        cx.notify();
    }

    fn confirm(&mut self, at: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, rows)) = self.groups.get(at.section) else { return };
        let Some((_, pick)) = rows.get(at.row) else { return };
        match pick {
            Pick::Go(route) => cx.emit(PaletteEvent::Go(route.clone())),
            Pick::Run(action) => cx.emit(PaletteEvent::Run(action.boxed_clone())),
            Pick::FindSymbol => {
                self.symbols.asked = true;
                self.state = cx.new(|cx| CommandState::new(window, cx));
                self.state.clone().update(cx, |s, cx| s.focus(window, cx));
                self.search("", cx);
            }
            Pick::ChooseRepo(kind) => {
                self.creating = Some(*kind);
                self.state = cx.new(|cx| CommandState::new(window, cx));
                self.state.clone().update(cx, |s, cx| s.focus(window, cx));
                self.search("", cx);
            }
        }
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let view = cx.weak_entity();
        let (query, confirm, cancel) = (view.clone(), view.clone(), view);
        let nothing = self.nothing();
        let placeholder = match self.creating {
            Some(CreateKind::Issue) => "Choose a repository for the new issue…",
            Some(CreateKind::Pull) => "Choose a repository for the new pull request…",
            None if self.symbols.asked => "Go to a symbol of this file or repository",
            None => "Search pull requests, issues, repositories and actions",
        };
        let mut command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .placeholder(placeholder)
            .aria_label("Command palette")
            .rounded(px(11.))
            .max_h(px(440.))
            .on_query(move |text, _, cx| {
                let _ = query.update(cx, |this, cx| this.search(text, cx));
            })
            .on_confirm(move |at, window, cx| {
                let _ = confirm.update(cx, |this, cx| this.confirm(at, window, cx));
            })
            .on_cancel(move |_, cx| {
                let _ = cancel.update(cx, |_, cx| cx.emit(PaletteEvent::Close));
            })
            .empty(move |_, _, _| div().p(px(24.)).text_center().child(nothing));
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
