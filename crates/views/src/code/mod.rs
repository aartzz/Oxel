//! Code browsing pages: repository home, folder/file browser, blame, commits, commit, compare, refs, and code search.

mod blame;
mod code_search;
mod commit;
mod commits;
mod compare;
mod file;
mod refs;

use std::{collections::HashSet, rc::Rc, sync::Arc};

use github::{
    code::{BranchSummary, ContentEntry, EntryCommit, GitTree, Languages, Release, TagItem, parse_folder_commits},
    models::{CommitItem, Repository},
};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::Change;
use sync::{Health, PageState, Priority, Want, code as wants};
use ui::{
    ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, Octicon, Scrollbar, Sizable, Spinner,
    TextBetween, color, keep_selection, octicon, time,
};

use crate::{
    Page, Route, avatar,
    bits::{counter, hstack, strong, tag, vstack},
    content::{Draw, Fold, OnFold, text_between},
    hub,
};

pub use blame::BlamePage;
pub use code_search::CodeSearchPage;
pub use commit::CommitPage;
pub use commits::CommitsPage;
pub use compare::ComparePage;
pub use refs::{BranchesPage, ReleasesPage, TagsPage};

use file::FileView;

gpui_kit::actions!(code, [Next, Previous, Open, GoToFile, CopyPermalink, OpenBlame, FindInFile, Leave, Refresh]);

pub fn bind_keys(cx: &mut App) {
    let nav = Some("Code && !Input");
    let page = Some("Code");
    cx.bind_keys([
        KeyBinding::new("j", Next, nav),
        KeyBinding::new("down", Next, nav),
        KeyBinding::new("k", Previous, nav),
        KeyBinding::new("up", Previous, nav),
        KeyBinding::new("enter", Open, nav),
        KeyBinding::new("t", GoToFile, nav),
        KeyBinding::new("y", CopyPermalink, nav),
        KeyBinding::new("b", OpenBlame, nav),
        KeyBinding::new("cmd-f", FindInFile, page),
        KeyBinding::new("cmd-r", Refresh, page),
        KeyBinding::new("escape", Leave, Some("Code > Input")),
        KeyBinding::new("escape", Leave, page),
    ]);
}

/// Background refresh interval for mutable refs (60 seconds).
pub const FRESH: u64 = 60;

/// Full commit SHAs are immutable and never need refreshing.
pub fn max_age_for(rev: &str) -> u64 {
    if wants::is_full_sha(rev) { u64::MAX } else { FRESH }
}

pub fn short_sha(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}m", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Linguist-inspired accent colors for the languages bar (0xRRGGBBAA).
pub fn language_color(lang: &str) -> u32 {
    match lang {
        "Rust" => 0xdea584ff,
        "TypeScript" => 0x3178c6ff,
        "JavaScript" => 0xf1e05aff,
        "Python" => 0x3572a5ff,
        "Go" => 0x00add8ff,
        "C" => 0x555555ff,
        "C++" => 0xf34b7dff,
        "C#" => 0x178600ff,
        "Java" => 0xb07219ff,
        "Swift" => 0xf05138ff,
        "Kotlin" => 0xa97bffff,
        "Ruby" => 0x701516ff,
        "HTML" => 0xe34c26ff,
        "CSS" | "SCSS" => 0x563d7cff,
        "Shell" | "Bash" => 0x89e051ff,
        "TOML" => 0x9c4221ff,
        "YAML" => 0xcb171eff,
        "JSON" => 0x292929ff,
        "Markdown" => 0x083fa1ff,
        _ => 0x8b949eff,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoTab {
    Code,
    Commits,
    Actions,
    Branches,
    Tags,
    Releases,
}

/// Shared repository header (owner / name, visibility, counts) and navigation tabs.
pub fn repo_header(account: u64, repo: &str, info: Option<&Repository>, active: RepoTab, cx: &App) -> Div {
    let p = cx.palette();
    let (owner, name) = repo.split_once('/').unwrap_or(("", repo));
    let visibility = info.map(|r| {
        if r.archived {
            "Archived"
        } else if r.private {
            "Private"
        } else {
            "Public"
        }
    });
    let default_branch = info.map(|r| r.default_branch.clone()).unwrap_or_default();

    let stat = |icon: Octicon, label: &'static str, count: u64| {
        hstack(4.)
            .px(px(8.))
            .h(px(26.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .text_size(px(12.))
            .child(octicon(icon, p.fg_muted).size(px(13.)))
            .child(div().text_color(color(p.fg_muted)).child(label))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format_count(count)))
    };

    let tab_btn =
        |id: &'static str, icon: Octicon, label: &'static str, count: Option<u64>, is_active: bool, route: Route| {
            hstack(6.)
                .id(id)
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(is_active)
                .h(px(38.))
                .px(px(10.))
                .cursor_pointer()
                .border_b_2()
                .border_color(if is_active { color(p.underline_nav_border_active) } else { transparent_black() })
                .text_size(px(13.))
                .when(is_active, |d| d.font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_default)))
                .when(!is_active, |d| {
                    d.text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default)).border_color(color(p.underline_nav_border_hover)))
                })
                .on_click(move |e, _, cx| {
                    let r = route.clone();
                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                })
                .child(octicon(icon, if is_active { p.fg_default } else { p.fg_muted }).size(px(14.)))
                .child(label)
                .children(count.filter(|&n| n > 0).map(|n| counter(format_count(n), p)))
        };

    let repo_str = repo.to_string();
    let repo_click = repo_str.clone();
    let repo_new_issue = repo_str.clone();
    let repo_new_pr = repo_str.clone();
    let repo_clone = repo_str.clone();
    let local_clone = hub(cx).read(cx).clone_of(repo).map(|c| c.path.clone());
    let archived = info.is_some_and(|r| r.archived);
    let issues_count = info.map(|r| r.open_issues_count);

    vstack(0.)
        .flex_none()
        .w_full()
        .bg(color(p.bg_muted))
        .border_b_1()
        .border_color(color(p.border_default))
        .child(
            hstack(8.)
                .px(px(20.))
                .pt(px(12.))
                .pb(px(6.))
                .child(octicon(Octicon::Repo, p.fg_muted))
                .child(
                    hstack(4.)
                        .id("repo-title-link")
                        .role(Role::Link)
                        .aria_label(format!("Repository {repo}"))
                        .cursor_pointer()
                        .text_size(px(16.))
                        .on_click(move |e, _, cx| {
                            let r = Route::Repo(repo_click.clone());
                            hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                        })
                        .when(!owner.is_empty(), |d| {
                            d.child(div().text_color(color(p.fg_link)).child(owner.to_string()))
                                .child(div().text_color(color(p.fg_muted)).child("/"))
                        })
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(p.fg_link))
                                .child(name.to_string()),
                        ),
                )
                .children(visibility.map(|v| {
                    let tint = if v == "Archived" { p.fg_attention } else { p.fg_muted };
                    let border = if v == "Archived" { p.border_attention_muted } else { p.border_default };
                    tag(v, tint, border)
                }))
                .child(div().flex_1())
                .child(match local_clone {
                    Some(path) => Button::new("repo-open-clone")
                        .small()
                        .icon(Octicon::DeviceDesktop)
                        .label("Open clone")
                        .on_click(move |e, _, cx| {
                            let path = path.clone();
                            hub(cx)
                                .clone()
                                .update(cx, |h, cx| h.open(0, Route::Local { path }, e.modifiers().platform, cx));
                        }),
                    None => Button::new("repo-clone").small().icon(Octicon::RepoClone).label("Clone…").on_click(
                        move |_, _, cx| {
                            let url = format!("https://github.com/{repo_clone}.git");
                            hub(cx).clone().update(cx, |h, cx| {
                                h.clone_prefill = Some(url);
                                h.open(0, Route::Clones, false, cx);
                            });
                        },
                    ),
                })
                .when_some(info, |d, r| {
                    d.child(stat(Octicon::Eye, "Watch", r.subscribers_count))
                        .child(stat(Octicon::RepoForked, "Fork", r.forks_count))
                        .child(stat(Octicon::Star, "Star", r.stargazers_count))
                }),
        )
        .child(
            hstack(2.)
                .px(px(16.))
                .child(tab_btn(
                    "tab-code",
                    Octicon::Code,
                    "Code",
                    None,
                    active == RepoTab::Code,
                    Route::Repo(repo_str.clone()),
                ))
                .child(tab_btn(
                    "tab-issues",
                    Octicon::IssueOpened,
                    "Issues",
                    issues_count,
                    false,
                    Route::Issues(format!("repo:{repo_str} is:open")),
                ))
                .child(tab_btn(
                    "tab-pulls",
                    Octicon::GitPullRequest,
                    "Pull requests",
                    None,
                    false,
                    Route::Pulls(format!("repo:{repo_str} is:open")),
                ))
                .child(tab_btn(
                    "tab-actions",
                    Octicon::Play,
                    "Actions",
                    None,
                    active == RepoTab::Actions,
                    Route::Actions { repo: repo_str.clone(), workflow: String::new(), query: String::new() },
                ))
                .child(tab_btn(
                    "tab-commits",
                    Octicon::GitCommit,
                    "Commits",
                    None,
                    active == RepoTab::Commits,
                    Route::Commits { repo: repo_str.clone(), rev: default_branch, path: String::new() },
                ))
                .child(tab_btn(
                    "tab-branches",
                    Octicon::GitBranch,
                    "Branches",
                    None,
                    active == RepoTab::Branches,
                    Route::Branches(repo_str.clone()),
                ))
                .child(tab_btn(
                    "tab-tags",
                    Octicon::Tag,
                    "Tags",
                    None,
                    active == RepoTab::Tags,
                    Route::Tags(repo_str.clone()),
                ))
                .child(tab_btn(
                    "tab-releases",
                    Octicon::Package,
                    "Releases",
                    None,
                    active == RepoTab::Releases,
                    Route::Releases(repo_str),
                ))
                .child(div().flex_1())
                .when(!archived, |d| {
                    d.child(
                        hstack(6.)
                            .child(
                                Button::new("repo-new-issue")
                                    .small()
                                    .ghost()
                                    .icon(Octicon::IssueOpened)
                                    .label("New issue")
                                    .on_click(move |e, _, cx| {
                                        let r = Route::NewIssue(repo_new_issue.clone());
                                        hub(cx)
                                            .clone()
                                            .update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                                    }),
                            )
                            .child(
                                Button::new("repo-new-pr")
                                    .small()
                                    .ghost()
                                    .icon(Octicon::GitPullRequest)
                                    .label("New pull request")
                                    .on_click(move |e, _, cx| {
                                        let r = Route::NewPull { repo: repo_new_pr.clone(), range: String::new() };
                                        hub(cx)
                                            .clone()
                                            .update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                                    }),
                            ),
                    )
                }),
        )
}

/// Unified loading / offline / error / empty placeholder for all code pages.
pub fn state_box(
    account: u64,
    state: &PageState,
    empty_msg: &'static str,
    on_retry: Rc<dyn Fn(&mut App)>,
    cx: &App,
) -> AnyElement {
    let p = cx.palette();
    let offline = hub(cx).read(cx).engine.status(account).health == Health::Offline;
    if let Some(error) = &state.error {
        return vstack(10.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(octicon(if offline { Octicon::CloudOffline } else { Octicon::Alert }, p.fg_muted).size(px(24.)))
            .child(div().text_color(color(p.fg_muted)).child(if offline {
                "You're offline. Nothing saved for this page yet.".to_string()
            } else {
                error.clone()
            }))
            .child(Button::new("retry-page").small().label("Try again").on_click(move |_, _, cx| on_retry(cx)))
            .into_any_element();
    }
    if state.loading {
        return vstack(10.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(Spinner::new())
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Loading…"))
            .into_any_element();
    }
    if offline {
        return vstack(8.)
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(octicon(Octicon::CloudOffline, p.fg_muted).size(px(24.)))
            .child(div().text_color(color(p.fg_muted)).child("You're offline. Showing what's saved."))
            .into_any_element();
    }
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.))
        .child(div().text_color(color(p.fg_muted)).child(empty_msg))
        .into_any_element()
}

/// Scores a fuzzy subsequence match of `query` against `path` (higher is better).
pub fn fuzzy_match(query: &str, path: &str) -> Option<i32> {
    let q: Vec<char> = query.trim().to_lowercase().chars().collect();
    if q.is_empty() {
        return Some(0);
    }
    let lower: Vec<char> = path.to_lowercase().chars().collect();
    let file_start = path.rfind('/').map_or(0, |i| i + 1);
    let file_name = &path[file_start..].to_lowercase();

    let mut qi = 0;
    let mut score = 0i32;
    let mut prev_matched = false;
    for (pi, &ch) in lower.iter().enumerate() {
        if qi < q.len() && ch == q[qi] {
            score += 10;
            if prev_matched {
                score += 15;
            }
            if pi == 0 || lower[pi - 1] == '/' || lower[pi - 1] == '_' || lower[pi - 1] == '-' || lower[pi - 1] == '.' {
                score += 12;
            }
            if pi >= file_start {
                score += 8;
            }
            prev_matched = true;
            qi += 1;
        } else {
            prev_matched = false;
        }
    }
    if qi < q.len() {
        return None;
    }
    if file_name == query.trim().to_lowercase().as_str() {
        score += 200;
    } else if file_name.starts_with(&query.trim().to_lowercase()) {
        score += 80;
    }
    score -= (path.len() as i32).min(120) / 4;
    Some(score)
}

/// Returns indices into `paths` sorted by descending fuzzy match score.
pub fn fuzzy_find_files(query: &str, paths: &[String]) -> Vec<usize> {
    let mut scored: Vec<(usize, i32)> =
        paths.iter().enumerate().filter_map(|(i, p)| fuzzy_match(query, p).map(|s| (i, s))).collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| paths[a.0].cmp(&paths[b.0])));
    scored.into_iter().map(|(i, _)| i).collect()
}

/// One row in a folder listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRow {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub kind: String,
}

/// Direct children of `dir` extracted from a recursive `GitTree`, folders first.
pub fn build_folder_entries(tree: &GitTree, dir: &str) -> Vec<FolderRow> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{}/", dir.trim_matches('/')) };
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for entry in &tree.tree {
        let Some(rest) = entry.path.strip_prefix(&prefix) else { continue };
        if rest.is_empty() {
            continue;
        }
        let (name, is_dir, kind) = match rest.split_once('/') {
            Some((folder, _)) => (folder.to_string(), true, "dir".to_string()),
            None => {
                let is_dir = entry.kind == "tree";
                let kind = if is_dir {
                    "dir"
                } else if entry.kind == "commit" {
                    "submodule"
                } else {
                    "file"
                };
                (rest.to_string(), is_dir, kind.to_string())
            }
        };
        if seen.insert(name.clone()) {
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}{name}") };
            rows.push(FolderRow { name, path, is_dir, kind });
        }
    }
    rows.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    rows
}

fn entries_from_contents(contents: &[ContentEntry]) -> Vec<FolderRow> {
    let mut rows: Vec<FolderRow> = contents
        .iter()
        .map(|c| FolderRow {
            name: c.name.clone(),
            path: c.path.clone(),
            is_dir: c.kind == "dir",
            kind: c.kind.clone(),
        })
        .collect();
    rows.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowseRow {
    LatestCommit,
    ParentDir,
    Entry(usize),
    ReadmeHead,
    ReadmeBlock(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefPickerTab {
    Branches,
    Tags,
}

pub struct CodePage {
    account: u64,
    repo: String,
    /// `""` means the repository's default branch.
    rev: String,
    path: String,
    /// The lines a link pointed at.
    lines: Option<(usize, usize)>,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    tree: Option<Arc<GitTree>>,
    entries: Vec<FolderRow>,
    entry_commits: Vec<Option<EntryCommit>>,
    latest_commit: Option<CommitItem>,
    readme_blocks: Vec<Block>,
    folds: HashSet<Fold>,
    languages: Languages,
    latest_release: Option<Release>,
    branches: Vec<BranchSummary>,
    tags: Vec<TagItem>,
    /// True once we know `path` points to a file (not a folder).
    is_file: bool,
    file_view: Option<Entity<FileView>>,
    /// Branch names with slashes: attempted once when GitHub answers 404.
    branch_repair_tried: bool,
    rows: Vec<BrowseRow>,
    list: ListState,
    selected: Option<usize>,
    /// Branch / tag picker dropdown.
    picker_open: bool,
    picker_tab: RefPickerTab,
    picker_input: Entity<InputState>,
    /// "Go to file" fuzzy finder (`t`).
    finder_open: bool,
    finder_input: Entity<InputState>,
    finder_files: Vec<String>,
    finder_matches: Vec<usize>,
    finder_selected: usize,
    focus: FocusHandle,
}

impl CodePage {
    pub fn new(
        account: u64,
        repo: String,
        rev: String,
        path: String,
        lines: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picker_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find a branch or tag…"));
        cx.subscribe(&picker_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let finder_input = cx.new(|cx| InputState::new(window, cx).placeholder("Go to file…"));
        cx.subscribe_in(&finder_input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let q = this.finder_input.read(cx).value().to_string();
                this.finder_matches = fuzzy_find_files(&q, &this.finder_files);
                this.finder_selected = 0;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                if let Some(&idx) = this.finder_matches.get(this.finder_selected)
                    && let Some(path) = this.finder_files.get(idx).cloned()
                {
                    this.finder_open = false;
                    this.navigate(this.rev.clone(), path, window, cx);
                }
            }
            _ => {}
        })
        .detach();

        let hub = hub(cx).clone();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => {
                this.reload(window, cx);
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            rev,
            path,
            lines,
            keys: HashSet::new(),
            repo_info: None,
            tree: None,
            entries: vec![],
            entry_commits: vec![],
            latest_commit: None,
            readme_blocks: vec![],
            folds: HashSet::new(),
            languages: Languages::new(),
            latest_release: None,
            branches: vec![],
            tags: vec![],
            is_file: false,
            file_view: None,
            branch_repair_tried: false,
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            selected: None,
            picker_open: false,
            picker_tab: RefPickerTab::Branches,
            picker_input,
            finder_open: false,
            finder_input,
            finder_files: vec![],
            finder_matches: vec![],
            finder_selected: 0,
            focus: cx.focus_handle(),
        };
        this.reload(window, cx);
        this.ask(max_age_for(&this.effective_rev()), cx);
        this
    }

    fn effective_rev(&self) -> String {
        if !self.rev.is_empty() {
            self.rev.clone()
        } else if let Some(info) = &self.repo_info
            && !info.default_branch.is_empty()
        {
            info.default_branch.clone()
        } else {
            "HEAD".into()
        }
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        let rev = self.effective_rev();
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::tree(&self.repo, &rev, true), max_age, cx);
        self.want(wants::commits(&self.repo, &rev, &self.path, 1), max_age, cx);
        if !self.is_file {
            self.want(wants::contents(&self.repo, &rev, &self.path), max_age, cx);
        }
        if self.path.is_empty() {
            self.want(wants::readme(&self.repo, &rev), max_age, cx);
            self.want(wants::languages(&self.repo), FRESH, cx);
            self.want(wants::releases(&self.repo), FRESH, cx);
        }
    }

    fn navigate(&mut self, rev: String, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.rev = rev;
        self.path = path.trim_matches('/').to_string();
        self.lines = None;
        self.is_file = false;
        self.entries.clear();
        self.entry_commits.clear();
        self.latest_commit = None;
        self.selected = None;
        self.picker_open = false;
        self.finder_open = false;
        self.branch_repair_tried = false;
        self.reload(window, cx);
        self.ask(max_age_for(&self.effective_rev()), cx);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let prev_default = self.repo_info.as_ref().map(|r| r.default_branch.clone()).unwrap_or_default();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();
        let new_default = self.repo_info.as_ref().map(|r| r.default_branch.clone()).unwrap_or_default();
        if self.rev.is_empty() && !new_default.is_empty() && new_default != prev_default {
            self.ask(FRESH, cx);
        }

        let rev = self.effective_rev();

        // Branches & tags (if fetched for picker or slash-branch repair).
        let br_key = wants::branches_rest(&self.repo).key();
        if let Ok(Some(list)) = store.list::<BranchSummary>(self.account, &br_key) {
            self.branches = list;
        }
        let tg_key = wants::tags(&self.repo).key();
        if let Ok(Some(list)) = store.list::<TagItem>(self.account, &tg_key) {
            self.tags = list;
        }

        // Slash-branch 404 repair: if tree or contents failed with 404 and path is non-empty, try moving segments into rev.
        let tree_key = wants::tree(&self.repo, &rev, true).key();
        let contents_key = wants::contents(&self.repo, &rev, &self.path).key();
        let engine = hub(cx).read(cx).engine.clone();
        let is_404 = |k: &str| {
            engine
                .page_state(self.account, k)
                .error
                .is_some_and(|e| e.to_lowercase().contains("not found") || e.contains("404"))
        };
        if !self.branch_repair_tried && !self.path.is_empty() && (is_404(&tree_key) || is_404(&contents_key)) {
            if self.branches.is_empty() {
                self.want(wants::branches_rest(&self.repo), FRESH, cx);
            } else {
                self.branch_repair_tried = true;
                let combined = format!("{}/{}", self.rev, self.path);
                if let Some(matched) = self
                    .branches
                    .iter()
                    .filter(|b| combined == b.name || combined.starts_with(&format!("{}/", b.name)))
                    .max_by_key(|b| b.name.len())
                {
                    let new_rev = matched.name.clone();
                    let new_path = combined.strip_prefix(&new_rev).unwrap_or("").trim_start_matches('/').to_string();
                    self.rev = new_rev;
                    self.path = new_path;
                    self.ask(FRESH, cx);
                    return;
                }
            }
        }

        // Recursive tree.
        if let Ok(Some(tree)) = store.page_as::<GitTree>(self.account, &tree_key) {
            let tree = Arc::new(tree);
            self.finder_files = tree.tree.iter().filter(|e| e.kind == "blob").map(|e| e.path.clone()).collect();
            if self.finder_open {
                let q = self.finder_input.read(cx).value().to_string();
                self.finder_matches = fuzzy_find_files(&q, &self.finder_files);
            }
            if !self.path.is_empty()
                && let Some(entry) = tree.tree.iter().find(|e| e.path == self.path)
            {
                self.is_file = entry.kind == "blob";
            }
            self.tree = Some(tree);
        }

        // Folder contents (may also reveal single file when tree isn't loaded yet).
        if !self.is_file {
            if let Ok(Some(list)) = store.page_as::<Vec<ContentEntry>>(self.account, &contents_key) {
                self.entries = entries_from_contents(&list);
            } else if let Ok(Some(single)) = store.page_as::<ContentEntry>(self.account, &contents_key)
                && single.kind == "file"
            {
                self.is_file = true;
            } else if let Some(tree) = &self.tree {
                self.entries = build_folder_entries(tree, &self.path);
            }
        }

        // Latest commit for current path.
        let commits_key = wants::commits(&self.repo, &rev, &self.path, 1).key();
        if let Ok(Some(list)) = store.page_as::<Vec<CommitItem>>(self.account, &commits_key) {
            self.latest_commit = list.into_iter().next();
        }

        // Last commit per folder entry (GraphQL batch up to 60 entries).
        if !self.is_file && !self.entries.is_empty() {
            let paths: Vec<String> = self.entries.iter().map(|e| e.path.clone()).collect();
            let fc_want = wants::folder_commits(&self.repo, &rev, &paths);
            let fc_key = fc_want.key();
            if let Ok(Some(val)) = store.page_as::<serde_json::Value>(self.account, &fc_key) {
                self.entry_commits = parse_folder_commits(&val, self.entries.len());
            } else if !self.keys.contains(&fc_key) {
                self.want(fc_want, max_age_for(&rev), cx);
            }
        }

        // Repo home extras: README, languages, latest release.
        if self.path.is_empty() {
            let readme_key = wants::readme(&self.repo, &rev).key();
            if let Ok(Some(saved)) = store.page(self.account, &readme_key) {
                self.readme_blocks = render::html::parse(&saved.body);
            }
            let lang_key = wants::languages(&self.repo).key();
            if let Ok(Some(langs)) = store.page_as::<Languages>(self.account, &lang_key) {
                self.languages = langs;
            }
            let rel_key = wants::releases(&self.repo).key();
            if let Ok(Some(rels)) = store.list::<Release>(self.account, &rel_key) {
                self.latest_release = rels.into_iter().find(|r| !r.draft);
            }
        } else {
            self.readme_blocks.clear();
        }

        // Ensure FileView exists when viewing a file.
        let sha = self.latest_commit.as_ref().map(|c| c.sha.clone()).unwrap_or_default();
        if self.is_file {
            let tree_data = self.tree.clone();
            match &self.file_view {
                Some(fv) => {
                    let path = self.path.clone();
                    fv.update(cx, |fv, cx| fv.set_target(rev.clone(), sha, path, tree_data, cx));
                }
                None => {
                    let view = cx.weak_entity();
                    let on_pick = Rc::new(move |new_path: String, window: &mut Window, cx: &mut App| {
                        let _ = view.update(cx, |this, cx| {
                            this.navigate(this.rev.clone(), new_path, window, cx);
                        });
                    });
                    let (account, repo, path) = (self.account, self.repo.clone(), self.path.clone());
                    let lines = self.lines;
                    let fv = cx.new(|cx| {
                        let mut f =
                            FileView::new(account, repo, rev.clone(), path, lines, tree_data, on_pick, window, cx);
                        f.set_commit_sha(sha);
                        f
                    });
                    self.file_view = Some(fv);
                }
            }
        }

        self.arrange_rows();
        cx.notify();
    }

    fn arrange_rows(&mut self) {
        let mut rows = Vec::new();
        if self.latest_commit.is_some() {
            rows.push(BrowseRow::LatestCommit);
        }
        if !self.path.is_empty() {
            rows.push(BrowseRow::ParentDir);
        }
        for i in 0..self.entries.len() {
            rows.push(BrowseRow::Entry(i));
        }
        if !self.readme_blocks.is_empty() {
            rows.push(BrowseRow::ReadmeHead);
            for i in 0..self.readme_blocks.len() {
                rows.push(BrowseRow::ReadmeBlock(i));
            }
        }
        self.list.reset(rows.len());
        self.rows = rows;
    }

    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker_open = !self.picker_open;
        if self.picker_open {
            self.finder_open = false;
            self.want(wants::branches_rest(&self.repo), FRESH, cx);
            self.want(wants::tags(&self.repo), FRESH, cx);
            self.picker_input.update(cx, |i, cx| {
                i.set_value("", window, cx);
                i.focus(window, cx);
            });
        } else {
            self.focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    fn open_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder_open = true;
        self.picker_open = false;
        let rev = self.effective_rev();
        self.want(wants::tree(&self.repo, &rev, true), max_age_for(&rev), cx);
        self.finder_matches = fuzzy_find_files("", &self.finder_files);
        self.finder_selected = 0;
        self.finder_input.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.finder_open {
            let count = self.finder_matches.len().min(100);
            if count > 0 {
                self.finder_selected = self.finder_selected.saturating_add_signed(by).min(count - 1);
                cx.notify();
            }
            return;
        }
        if self.is_file || self.entries.is_empty() {
            return;
        }
        let next = match self.selected {
            Some(i) => i.saturating_add_signed(by).min(self.entries.len() - 1),
            None => 0,
        };
        self.selected = Some(next);
        if let Some(row_idx) = self.rows.iter().position(|r| *r == BrowseRow::Entry(next)) {
            self.list.scroll_to_reveal_item(row_idx);
        }
        cx.notify();
    }

    fn controls_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let rev_label = if self.rev.is_empty() {
            self.repo_info
                .as_ref()
                .map(|r| r.default_branch.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "main".into())
        } else {
            self.rev.clone()
        };
        let repo_name = self.repo.split('/').next_back().unwrap_or(&self.repo).to_string();
        let parts: Vec<&str> = self.path.split('/').filter(|s| !s.is_empty()).collect();

        let mut crumbs = hstack(4.).flex_1().min_w_0().overflow_hidden().text_size(px(13.));
        if !parts.is_empty() {
            crumbs = crumbs.child(
                div()
                    .id("crumb-root")
                    .role(Role::Link)
                    .aria_label(format!("Root of {repo_name}"))
                    .cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.navigate(this.rev.clone(), String::new(), window, cx)),
                    )
                    .child(repo_name),
            );
            let mut acc = String::new();
            for (i, part) in parts.iter().enumerate() {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(part);
                let is_last = i + 1 == parts.len();
                let target = acc.clone();
                crumbs = crumbs.child(div().text_color(color(p.fg_muted)).child("/")).child(
                    div()
                        .id(("crumb", i))
                        .role(Role::Link)
                        .aria_label((*part).to_string())
                        .when(!is_last, |d| {
                            d.cursor_pointer().text_color(color(p.fg_link)).hover(|s| s.underline()).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.navigate(this.rev.clone(), target.clone(), window, cx);
                                }),
                            )
                        })
                        .when(is_last, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child((*part).to_string()),
                );
            }
        }

        let account = self.account;
        let search_route = Route::CodeSearch { repo: Some(self.repo.clone()), query: String::new() };
        let compare_route = Route::Compare { repo: self.repo.clone(), range: String::new() };

        hstack(8.)
            .flex_none()
            .px(px(20.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                Button::new("ref-picker")
                    .small()
                    .icon(Octicon::GitBranch)
                    .label(rev_label)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_picker(window, cx))),
            )
            .child(crumbs)
            .child(
                Button::new("go-to-file")
                    .small()
                    .icon(Octicon::Search)
                    .label("Go to file")
                    .on_click(cx.listener(|this, _, window, cx| this.open_finder(window, cx))),
            )
            .child(Button::new("open-compare").small().icon(Octicon::GitCompare).label("Compare").on_click(
                move |e, _, cx| {
                    let r = compare_route.clone();
                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                },
            ))
            .child(Button::new("open-code-search").small().icon(Octicon::Code).label("Search code").on_click(
                move |e, _, cx| {
                    let r = search_route.clone();
                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                },
            ))
    }

    fn picker_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let needle = self.picker_input.read(cx).value().to_lowercase();
        let current = self.effective_rev();
        let names: Vec<String> = match self.picker_tab {
            RefPickerTab::Branches => self
                .branches
                .iter()
                .map(|b| b.name.clone())
                .filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle))
                .take(50)
                .collect(),
            RefPickerTab::Tags => self
                .tags
                .iter()
                .map(|t| t.name.clone())
                .filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle))
                .take(50)
                .collect(),
        };
        let tab_btn = |id: &'static str, label: &'static str, tab: RefPickerTab| {
            let on = self.picker_tab == tab;
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(on)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(4.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(color(p.bg_neutral_muted)).font_weight(FontWeight::SEMIBOLD))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.picker_tab = tab;
                    cx.notify();
                }))
                .child(label)
        };
        let items: Vec<AnyElement> = names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let active = name == current;
                let pick = name.clone();
                hstack(8.)
                    .id(("ref-opt", i))
                    .role(Role::ListItem)
                    .aria_label(name.clone())
                    .aria_selected(active)
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.navigate(pick.clone(), this.path.clone(), window, cx);
                    }))
                    .child(
                        div().w(px(14.)).children(active.then(|| octicon(Octicon::Check, p.fg_default).size(px(13.)))),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(name))
                    .into_any_element()
            })
            .collect();

        vstack(6.)
            .id("ref-picker-popover")
            .occlude()
            .w(px(300.))
            .max_h(px(340.))
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .child(Input::new(&self.picker_input).small().aria_label("Filter branches or tags"))
            .child(hstack(4.).child(tab_btn("pick-branches", "Branches", RefPickerTab::Branches)).child(tab_btn(
                "pick-tags",
                "Tags",
                RefPickerTab::Tags,
            )))
            .child(
                div()
                    .id("ref-picker-scroll")
                    .flex_1()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .when(items.is_empty(), |d| {
                        d.child(div().p(px(12.)).text_size(px(12.)).text_color(color(p.fg_muted)).child("No matches."))
                    })
                    .children(items),
            )
    }

    fn finder_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let rows: Vec<AnyElement> = self
            .finder_matches
            .iter()
            .take(40)
            .enumerate()
            .map(|(row_i, &file_i)| {
                let path = self.finder_files[file_i].clone();
                let selected = row_i == self.finder_selected;
                let pick = path.clone();
                hstack(8.)
                    .id(("finder-row", row_i))
                    .role(Role::ListItem)
                    .aria_label(path.clone())
                    .aria_selected(selected)
                    .px(px(12.))
                    .py(px(6.))
                    .cursor_pointer()
                    .bg(color(if selected { p.control_transparent_bg_selected } else { p.overlay_bg }))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.finder_open = false;
                        this.navigate(this.rev.clone(), pick.clone(), window, cx);
                    }))
                    .child(octicon(Octicon::File, p.fg_muted).size(px(14.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(cx.look().code_font.clone())
                            .text_size(px(12.))
                            .child(path),
                    )
                    .into_any_element()
            })
            .collect();

        vstack(0.)
            .id("file-finder")
            .occlude()
            .w(px(560.))
            .max_h(px(420.))
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .child(div().p(px(8.)).border_b_1().border_color(color(p.border_default)).child(
                Input::new(&self.finder_input).prefix(octicon(Octicon::Search, p.fg_muted)).aria_label("Go to file"),
            ))
            .child(
                div()
                    .id("file-finder-list")
                    .flex_1()
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .when(rows.is_empty(), |d| {
                        d.child(
                            div().p(px(16.)).text_center().text_color(color(p.fg_muted)).child("No matching files."),
                        )
                    })
                    .children(rows),
            )
    }

    fn right_sidebar(&self, cx: &App) -> impl IntoElement {
        let p = cx.palette();
        let info = self.repo_info.as_ref();
        let account = self.account;

        let total_lang: u64 = self.languages.values().sum();
        let mut langs: Vec<(&String, &u64)> = self.languages.iter().collect();
        langs.sort_by(|a, b| b.1.cmp(a.1));

        vstack(16.)
            .w(px(280.))
            .flex_none()
            .pl(px(20.))
            .pt(px(16.))
            .pb(px(24.))
            .child(
                vstack(8.)
                    .pb(px(16.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(strong("About"))
                    .child(
                        div().text_size(px(13.)).text_color(color(p.fg_muted)).child(
                            info.and_then(|r| r.description.clone())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "No description provided.".into()),
                        ),
                    )
                    .when_some(info.and_then(|r| r.homepage.clone()).filter(|s| !s.is_empty()), |d, url| {
                        let open = url.clone();
                        d.child(
                            hstack(6.)
                                .id("repo-homepage")
                                .role(Role::Link)
                                .aria_label(url.clone())
                                .cursor_pointer()
                                .text_size(px(12.))
                                .text_color(color(p.fg_link))
                                .on_click(move |_, _, cx| cx.open_url(&open))
                                .child(octicon(Octicon::Link, p.fg_muted).size(px(13.)))
                                .child(div().truncate().child(url)),
                        )
                    })
                    .when_some(info.filter(|r| !r.topics.is_empty()), |d, r| {
                        d.child(hstack(4.).flex_wrap().children(r.topics.iter().map(|t| {
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(color(p.bg_accent_muted))
                                .text_color(color(p.fg_accent))
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(t.clone())
                        })))
                    })
                    .when_some(info.and_then(|r| r.license.as_ref()).filter(|l| !l.name.is_empty()), |d, lic| {
                        d.child(
                            hstack(6.)
                                .text_size(px(12.))
                                .text_color(color(p.fg_muted))
                                .child(octicon(Octicon::Law, p.fg_muted).size(px(13.)))
                                .child(lic.name.clone()),
                        )
                    }),
            )
            .when_some(self.latest_release.as_ref(), |d, rel| {
                let rel_route = Route::Releases(self.repo.clone());
                let title = rel.name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| rel.tag_name.clone());
                let when = rel.published_at.as_deref().unwrap_or(&rel.created_at);
                d.child(
                    vstack(6.)
                        .pb(px(16.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(strong("Releases"))
                        .child(
                            hstack(6.)
                                .id("sidebar-release")
                                .role(Role::Link)
                                .aria_label(format!("Latest release {title}"))
                                .cursor_pointer()
                                .on_click(move |e, _, cx| {
                                    let r = rel_route.clone();
                                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                                })
                                .child(octicon(Octicon::Tag, p.fg_open).size(px(14.)))
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(13.)).child(title))
                                .child(tag("Latest", p.fg_success, p.border_success_muted)),
                        )
                        .child(
                            div().text_size(px(12.)).text_color(color(p.fg_muted)).child(time::ago(when, time::now())),
                        ),
                )
            })
            .when(total_lang > 0, |d| {
                let segments: Vec<AnyElement> = langs
                    .iter()
                    .map(|(name, bytes)| {
                        let frac = (**bytes as f32 / total_lang as f32).max(0.01);
                        div()
                            .h_full()
                            .flex_grow(1.)
                            .flex_basis(px(frac * 240.))
                            .bg(color(language_color(name)))
                            .into_any_element()
                    })
                    .collect();
                let legend: Vec<AnyElement> = langs
                    .iter()
                    .take(6)
                    .map(|(name, bytes)| {
                        let pct = **bytes as f64 * 100.0 / total_lang as f64;
                        hstack(5.)
                            .text_size(px(12.))
                            .child(div().size(px(8.)).rounded_full().bg(color(language_color(name))))
                            .child(div().font_weight(FontWeight::MEDIUM).child((*name).clone()))
                            .child(div().text_color(color(p.fg_muted)).child(format!("{pct:.1}%")))
                            .into_any_element()
                    })
                    .collect();
                d.child(
                    vstack(8.)
                        .child(strong("Languages"))
                        .child(
                            div()
                                .w_full()
                                .h(px(8.))
                                .rounded_full()
                                .overflow_hidden()
                                .flex()
                                .gap(px(1.))
                                .children(segments),
                        )
                        .child(hstack(10.).flex_wrap().children(legend)),
                )
            })
    }

    fn browse_row(&self, index: usize, now: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).copied() else { return div().into_any_element() };
        let p = cx.palette();
        let account = self.account;
        let is_last_entry = matches!(row, BrowseRow::Entry(i) if i + 1 == self.entries.len());

        let inner = match row {
            BrowseRow::LatestCommit => {
                let Some(c) = &self.latest_commit else { return div().into_any_element() };
                let who = c
                    .author
                    .as_ref()
                    .map(|u| u.login.clone())
                    .or_else(|| c.commit.author.as_ref().map(|a| a.name.clone()))
                    .unwrap_or_default();
                let pic = c.author.as_ref().map(|u| u.avatar_url.clone()).unwrap_or_default();
                let when = c.commit.committer.as_ref().map(|a| time::ago(&a.date, now)).unwrap_or_default();
                let commit_route = Route::Commit { repo: self.repo.clone(), sha: c.sha.clone() };
                let hist_route =
                    Route::Commits { repo: self.repo.clone(), rev: self.effective_rev(), path: self.path.clone() };
                hstack(8.)
                    .w_full()
                    .h(px(44.))
                    .px(px(12.))
                    .mt(px(16.))
                    .bg(color(p.bg_muted))
                    .border_1()
                    .border_color(color(p.border_default))
                    .rounded_t(px(6.))
                    .text_size(px(13.))
                    .child(avatar(account, &pic, 20., cx))
                    .child(strong(who))
                    .child(
                        div()
                            .id("latest-commit-msg")
                            .role(Role::Link)
                            .aria_label(c.title().to_string())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .text_color(color(p.fg_muted))
                            .hover(|s| s.text_color(color(p.fg_link)))
                            .on_click(move |e, _, cx| {
                                let r = commit_route.clone();
                                hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                            })
                            .child(c.title().to_string()),
                    )
                    .child(
                        div()
                            .font_family(cx.look().code_font.clone())
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(short_sha(&c.sha).to_string()),
                    )
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(when))
                    .child(
                        Button::new("folder-history").small().ghost().icon(Octicon::History).label("History").on_click(
                            move |e, _, cx| {
                                let r = hist_route.clone();
                                hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                            },
                        ),
                    )
                    .into_any_element()
            }
            BrowseRow::ParentDir => {
                let parent = self.path.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string());
                hstack(10.)
                    .id("parent-dir")
                    .role(Role::ListItem)
                    .aria_label("Parent folder")
                    .w_full()
                    .h(px(38.))
                    .px(px(14.))
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.navigate(this.rev.clone(), parent.clone(), window, cx);
                    }))
                    .child(octicon(Octicon::FileDirectoryFill, p.fg_accent))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(".."))
                    .into_any_element()
            }
            BrowseRow::Entry(i) => {
                let entry = &self.entries[i];
                let selected = self.selected == Some(i);
                let (icon, tint) = match entry.kind.as_str() {
                    "dir" => (Octicon::FileDirectoryFill, p.fg_accent),
                    "symlink" => (Octicon::FileSymlinkFile, p.fg_muted),
                    "submodule" => (Octicon::FileSubmodule, p.fg_muted),
                    _ => (Octicon::File, p.fg_muted),
                };
                let commit = self.entry_commits.get(i).and_then(|c| c.as_ref());
                let msg = commit.map(|c| c.message_headline.clone()).unwrap_or_default();
                let ago = commit.map(|c| time::ago(&c.committed_date, now)).unwrap_or_default();
                let target_path = entry.path.clone();
                let target_rev = self.rev.clone();
                let repo_clone = self.repo.clone();
                let is_first_without_commit = i == 0 && self.latest_commit.is_none() && self.path.is_empty();

                hstack(10.)
                    .id(("entry", i))
                    .role(Role::ListItem)
                    .aria_label(format!("{} {}", if entry.is_dir { "Folder" } else { "File" }, entry.name))
                    .aria_selected(selected)
                    .w_full()
                    .h(px(38.))
                    .px(px(14.))
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .when(is_first_without_commit, |d| d.mt(px(16.)).border_t_1().rounded_t(px(6.)))
                    .when(is_last_entry, |d| d.rounded_b(px(6.)))
                    .border_color(color(p.border_default))
                    .bg(color(if selected { p.control_transparent_bg_selected } else { p.bg_default }))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if e.modifiers().platform {
                            let r = Route::Code {
                                repo: repo_clone.clone(),
                                rev: target_rev.clone(),
                                path: target_path.clone(),
                            };
                            hub(cx).clone().update(cx, |h, cx| h.open(account, r, true, cx));
                        } else {
                            this.navigate(this.rev.clone(), target_path.clone(), window, cx);
                        }
                    }))
                    .child(octicon(icon, tint))
                    .child(div().w(px(220.)).flex_none().truncate().text_size(px(13.)).child(entry.name.clone()))
                    .child(
                        div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(msg),
                    )
                    .child(
                        div()
                            .w(px(100.))
                            .flex_none()
                            .text_right()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(ago),
                    )
                    .into_any_element()
            }
            BrowseRow::ReadmeHead => hstack(8.)
                .w_full()
                .h(px(40.))
                .px(px(16.))
                .mt(px(20.))
                .bg(color(p.bg_muted))
                .border_1()
                .border_color(color(p.border_default))
                .rounded_t(px(6.))
                .child(octicon(Octicon::Book, p.fg_muted))
                .child(strong("README"))
                .into_any_element(),
            BrowseRow::ReadmeBlock(b) => {
                let Some(block) = self.readme_blocks.get(b) else { return div().into_any_element() };
                let last = b + 1 == self.readme_blocks.len();
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                        this.list.remeasure();
                        cx.notify();
                    });
                });
                let room = (f32::from(window.viewport_size().width) - 360.).clamp(320., 860.);
                let mut draw = Draw::new(account, 2, &self.folds, on_fold, room).at(b, b as u64);
                div()
                    .id(("readme-block", b))
                    .w_full()
                    .px(px(24.))
                    .pt(px(if b == 0 { 20. } else { 0. }))
                    .pb(px(16.))
                    .bg(color(p.bg_default))
                    .border_l_1()
                    .border_r_1()
                    .when(last, |d| d.mb(px(24.)).border_b_1().rounded_b(px(6.)))
                    .border_color(color(p.border_default))
                    .flex()
                    .flex_col()
                    .child(draw.block(block, Some(window), cx))
                    .into_any_element()
            }
        };

        div().id(("browse-row", index)).w_full().flex().flex_col().child(inner).into_any_element()
    }
}

impl Focusable for CodePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for CodePage {
    fn title(&self, _: &App) -> SharedString {
        if self.path.is_empty() {
            self.repo.clone().into()
        } else {
            let leaf = self.path.rsplit('/').next().unwrap_or(&self.path);
            let short = self.repo.split('/').next_back().unwrap_or(&self.repo);
            format!("{leaf} · {short}").into()
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        self.repo.replace('/', " / ").into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        let icon = if self.path.is_empty() { Octicon::Repo } else { Octicon::Code };
        (icon, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        if self.rev.is_empty() && self.path.is_empty() {
            Some(Route::Repo(self.repo.clone()))
        } else {
            let (repo, rev, path) = (self.repo.clone(), self.rev.clone(), self.path.clone());
            Some(match self.lines {
                Some((from, to)) => Route::Lines { repo, rev, path, from, to },
                None => Route::Code { repo, rev, path },
            })
        }
    }
}

impl Render for CodePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let wide = window.viewport_size().width > px(1000.);
        let show_sidebar = self.path.is_empty() && !self.is_file && wide;

        let body: AnyElement = if self.is_file
            && let Some(fv) = &self.file_view
        {
            div().flex_1().min_h_0().w_full().child(fv.clone()).into_any_element()
        } else if self.rows.is_empty() {
            let rev = self.effective_rev();
            let key = wants::contents(&self.repo, &rev, &self.path).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box(
                self.account,
                &state,
                "This folder is empty.",
                Rc::new(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                }),
                cx,
            )
        } else {
            let now = time::now();
            let view = cx.entity();
            let rows = list(self.list.clone(), move |i, window, cx| {
                view.update(cx, |this, cx| this.browse_row(i, now, window, cx))
            })
            .size_full();
            let view = cx.entity();
            let between: TextBetween = Rc::new(move |from, to, cx| {
                let this = view.read(cx);
                let account = this.account;
                text_between(from, to, cx, |b| {
                    let draw = Draw::new(account, 2, &this.folds, Rc::new(|_, _, _| {}), 0.);
                    Some((draw.at(b as usize, b), this.readme_blocks.get(b as usize)?))
                })
            });
            let rows = keep_selection(format!("readme {}", self.path), between, rows);
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .px(px(20.))
                .child(div().relative().flex_1().min_w_0().h_full().child(rows).child(Scrollbar::vertical(&self.list)))
                .when(show_sidebar, |d| d.child(self.right_sidebar(cx)))
                .into_any_element()
        };

        div()
            .id("code-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| {
                if this.finder_open {
                    if let Some(&idx) = this.finder_matches.get(this.finder_selected)
                        && let Some(path) = this.finder_files.get(idx).cloned()
                    {
                        this.finder_open = false;
                        this.navigate(this.rev.clone(), path, window, cx);
                    }
                } else if let Some(sel) = this.selected
                    && let Some(entry) = this.entries.get(sel)
                {
                    let path = entry.path.clone();
                    this.navigate(this.rev.clone(), path, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoToFile, window, cx| this.open_finder(window, cx)))
            .on_action(cx.listener(|this, _: &CopyPermalink, _, cx| {
                let url = if let Some(fv) = &this.file_view
                    && this.is_file
                {
                    fv.read(cx).permalink()
                } else {
                    let rev = this.latest_commit.as_ref().map_or_else(|| this.effective_rev(), |c| c.sha.clone());
                    Route::Code { repo: this.repo.clone(), rev, path: this.path.clone() }.url()
                };
                cx.write_to_clipboard(ClipboardItem::new_string(url));
            }))
            .on_action(cx.listener(|this, _: &OpenBlame, _, cx| {
                if this.is_file {
                    let route =
                        Route::Blame { repo: this.repo.clone(), rev: this.effective_rev(), path: this.path.clone() };
                    let account = this.account;
                    hub(cx).clone().update(cx, |h, cx| h.open(account, route, false, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &FindInFile, window, cx| {
                if this.is_file
                    && let Some(fv) = &this.file_view
                {
                    fv.update(cx, |fv, cx| fv.open_find(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| {
                let mut handled = false;
                if this.finder_open {
                    this.finder_open = false;
                    handled = true;
                }
                if this.picker_open {
                    this.picker_open = false;
                    handled = true;
                }
                if let Some(fv) = &this.file_view {
                    handled |= fv.update(cx, |fv, cx| fv.close_find(cx));
                }
                if handled {
                    this.focus.clone().focus(window, cx);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                if let Some(fv) = &this.file_view
                    && this.is_file
                {
                    fv.update(cx, |fv, cx| fv.refresh(cx));
                }
                cx.notify();
            }))
            .child(repo_header(self.account, &self.repo, self.repo_info.as_ref(), RepoTab::Code, cx))
            .child(self.controls_bar(cx))
            .child(body)
            .when(self.picker_open, |d| {
                d.child(
                    deferred(
                        div()
                            .absolute()
                            .top(px(136.))
                            .left(px(20.))
                            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                this.picker_open = false;
                                cx.notify();
                            }))
                            .child(self.picker_popover(cx)),
                    )
                    .with_priority(1),
                )
            })
            .when(self.finder_open, |d| {
                d.child(
                    deferred(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(color(p.overlay_backdrop_bg))
                            .flex()
                            .justify_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.finder_open = false;
                                    this.focus.clone().focus(window, cx);
                                    cx.notify();
                                }),
                            )
                            .child(div().mt(px(72.)).child(self.finder_overlay(cx))),
                    )
                    .with_priority(2),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::code::TreeEntry;

    use super::*;

    #[test]
    fn builds_folder_entries_dirs_first() {
        let tree = GitTree {
            sha: "abc".into(),
            truncated: false,
            tree: vec![
                TreeEntry { path: "README.md".into(), kind: "blob".into(), ..Default::default() },
                TreeEntry { path: "src".into(), kind: "tree".into(), ..Default::default() },
                TreeEntry { path: "src/main.rs".into(), kind: "blob".into(), ..Default::default() },
                TreeEntry { path: "src/net/http.rs".into(), kind: "blob".into(), ..Default::default() },
                TreeEntry { path: "Cargo.toml".into(), kind: "blob".into(), ..Default::default() },
            ],
        };
        let root = build_folder_entries(&tree, "");
        assert_eq!(root.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["src", "Cargo.toml", "README.md"]);
        assert!(root[0].is_dir);

        let src = build_folder_entries(&tree, "src");
        assert_eq!(src.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["net", "main.rs"]);
        assert!(src[0].is_dir);
    }

    #[test]
    fn fuzzy_file_finding_ranks_best_matches_first() {
        let paths = vec![
            "crates/render/src/diff.rs".into(),
            "crates/views/src/code/file.rs".into(),
            "docs/file_format.md".into(),
            "src/file.rs".into(),
            "README.md".into(),
        ];
        let hits = fuzzy_find_files("file.rs", &paths);
        assert_eq!(paths[hits[0]], "src/file.rs");
        assert_eq!(paths[hits[1]], "crates/views/src/code/file.rs");
        assert!(!hits.contains(&4));
    }
}
