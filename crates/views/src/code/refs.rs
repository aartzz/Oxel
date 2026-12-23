//! Branches, Tags, and Releases pages.

use std::{collections::HashSet, rc::Rc};

use github::{
    code::{GqlBranch, GqlBranchesData, Release, TagItem},
    editing::Branch,
    models::Repository,
};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::Change;
use sync::{Priority, Want, code as wants};
use ui::{
    ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, Octicon, Scrollbar, TextBetween, Tooltip, color,
    keep_selection, octicon, time,
};

use super::{FRESH, Leave, Refresh, format_bytes, page_heading, releases_or_tags, short_sha, state_box};
use crate::{
    Page, Route, avatar,
    bits::{counter, hstack, login, page_column, page_room, page_row, row_height, strong, tag, vstack},
    content::{Draw, Fold, OnFold, PART, text_between},
    hub,
};

const STALE_SECONDS: i64 = 90 * 86_400;

// ---------------------------------------------------------------------------
// BranchesPage
// ---------------------------------------------------------------------------

pub struct BranchesPage {
    pub(super) account: u64,
    pub(super) repo: String,
    keys: HashSet<String>,
    pub(super) repo_info: Option<Repository>,
    pub(super) default_branch: String,
    pub(super) branches: Vec<GqlBranch>,
    pub(super) protected: HashSet<String>,
    /// Names and commits of the branches that were deleted here, for bringing them back.
    pub(super) deleted: Vec<(String, String)>,
    filter: Entity<InputState>,
    focus: FocusHandle,
}

impl BranchesPage {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter branches…"));
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            keys: HashSet::new(),
            repo_info: None,
            default_branch: String::new(),
            branches: vec![],
            protected: HashSet::new(),
            deleted: vec![],
            filter,
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        let base = if self.default_branch.is_empty() { "HEAD" } else { &self.default_branch };
        self.want(wants::branches(&self.repo, base), max_age, cx);
        self.want(wants::branches_rest(&self.repo), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let prev_default = self.default_branch.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();
        if let Some(info) = &self.repo_info
            && !info.default_branch.is_empty()
        {
            self.default_branch = info.default_branch.clone();
        }
        if prev_default.is_empty() && !self.default_branch.is_empty() {
            self.want(wants::branches(&self.repo, &self.default_branch), FRESH, cx);
        }

        let base = if self.default_branch.is_empty() { "HEAD" } else { &self.default_branch };
        let key = wants::branches(&self.repo, base).key();
        if let Ok(Some(data)) = store.page_as::<GqlBranchesData>(self.account, &key)
            && let Some(repo) = data.repository
        {
            if let Some(def) = repo.default_branch_ref
                && !def.name.is_empty()
            {
                self.default_branch = def.name;
            }
            self.branches = repo.refs.nodes;
        }
        let key = wants::branches_rest(&self.repo).key();
        if let Ok(Some(list)) = store.page_as::<Vec<Branch>>(self.account, &key) {
            self.protected = list.into_iter().filter(|b| b.protected).map(|b| b.name).collect();
        }
        cx.notify();
    }

    fn branch_row(&self, b: &GqlBranch, idx: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let account = self.account;
        let is_default = b.name == self.default_branch;
        let code_route = Route::Code { repo: self.repo.clone(), rev: b.name.clone(), path: String::new() };
        let cmp_route =
            Route::Compare { repo: self.repo.clone(), range: format!("{}...{}", self.default_branch, b.name) };
        let when = b.target.as_ref().map(|t| time::ago(&t.committed_date, now)).unwrap_or_default();
        let author = b
            .target
            .as_ref()
            .and_then(|t| t.author.as_ref())
            .and_then(|a| a.user.as_ref().map(|u| u.login.as_str()).filter(|s| !s.is_empty()).or(Some(a.name.as_str())))
            .unwrap_or("");
        // Note: GraphQL compare(headRef: default) returns aheadBy = default ahead of branch (= branch behind),
        // behindBy = default behind branch (= branch ahead).
        let (ahead, behind) = b.compare.as_ref().map_or((0, 0), |c| (c.behind_by, c.ahead_by));
        let max_bar = ahead.max(behind).max(1) as f32;
        let behind_w = (behind as f32 / max_bar * 48.).min(48.);
        let ahead_w = (ahead as f32 / max_bar * 48.).min(48.);
        let pr = b.associated_pull_requests.nodes.first();

        hstack(12.)
            .id(("branch", idx))
            .role(Role::ListItem)
            .aria_label(b.name.clone())
            .w_full()
            .px(px(16.))
            .min_h(row_height(56., 44., cx))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(8.)
                            .child(
                                div()
                                    .id(("branch-name", idx))
                                    .role(Role::Link)
                                    .aria_label(format!("Browse branch {}", b.name))
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(color(p.bg_accent_muted))
                                    .text_color(color(p.fg_accent))
                                    .font_family(cx.look().code_font.clone())
                                    .text_size(px(12.))
                                    .cursor_pointer()
                                    .hover(|s| s.underline())
                                    .on_click(move |e, _, cx| {
                                        let r = code_route.clone();
                                        hub(cx)
                                            .clone()
                                            .update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                                    })
                                    .child(b.name.clone()),
                            )
                            .when(is_default, |d| d.child(tag("Default", p.fg_muted, p.border_default)))
                            .when(self.protected.contains(&b.name), |d| {
                                d.child(
                                    div()
                                        .id(("protected", idx))
                                        .tooltip(|w, cx| Tooltip::new("Protected by a rule").build(w, cx))
                                        .child(octicon(Octicon::ShieldLock, p.fg_muted)),
                                )
                            }),
                    )
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(if author.is_empty() {
                        format!("Updated {when}")
                    } else {
                        format!("Updated {when} by {author}")
                    })),
            )
            .when(!is_default, |d| {
                d.child(
                    hstack(6.)
                        .flex_none()
                        .w(px(150.))
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(
                            hstack(4.)
                                .w(px(68.))
                                .justify_end()
                                .child(behind.to_string())
                                .child(div().w(px(behind_w)).h(px(4.)).rounded_l(px(2.)).bg(color(p.fg_muted))),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(color(p.border_default)))
                        .child(
                            hstack(4.)
                                .w(px(68.))
                                .child(div().w(px(ahead_w)).h(px(4.)).rounded_r(px(2.)).bg(color(p.fg_success)))
                                .child(ahead.to_string()),
                        ),
                )
            })
            .child(div().flex().flex_none().justify_end().w(px(84.)).when_some(pr, |d, pr| {
                let pr_route = Route::pull(&self.repo, pr.number);
                let (icon, tint) = match pr.state.as_str() {
                    "MERGED" => (Octicon::GitMerge, p.fg_done),
                    "CLOSED" => (Octicon::GitPullRequestClosed, p.fg_closed),
                    _ if pr.is_draft => (Octicon::GitPullRequestDraft, p.fg_muted),
                    _ => (Octicon::GitPullRequest, p.fg_open),
                };
                d.child(
                    hstack(4.)
                        .id(("branch-pr", idx))
                        .role(Role::Link)
                        .aria_label(format!("Pull request #{}", pr.number))
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .border_1()
                        .border_color(color(p.border_default))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(move |e, _, cx| {
                            let r = pr_route.clone();
                            hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                        })
                        .child(octicon(icon, tint).size(px(14.)))
                        .child(format!("#{}", pr.number)),
                )
            }))
            .when(!is_default && !self.default_branch.is_empty(), |d| {
                d.child(Button::new(("cmp-branch", idx)).small().ghost().label("Compare").on_click(move |e, _, cx| {
                    let r = cmp_route.clone();
                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                }))
            })
            .when(self.may_change(cx), |d| d.child(self.branch_menu(&b.name, idx, cx.weak_entity())))
            .into_any_element()
    }
}

impl Focusable for BranchesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for BranchesPage {
    fn title(&self, _: &App) -> SharedString {
        format!("Branches · {}", self.repo.split('/').next_back().unwrap_or(&self.repo)).into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Branches", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::GitBranch, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Branches(self.repo.clone()))
    }
}

impl Render for BranchesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let needle = self.filter.read(cx).value().to_lowercase();
        let now = time::now();

        let filtered: Vec<&GqlBranch> =
            self.branches.iter().filter(|b| needle.is_empty() || b.name.to_lowercase().contains(&needle)).collect();

        let me = hub(cx).read(cx).accounts.iter().find(|a| a.id == self.account).map(|a| a.login.clone());
        let is_mine = |b: &GqlBranch| {
            let author = b.target.as_ref().and_then(|t| t.author.as_ref()?.user.as_ref().map(|u| u.login.clone()));
            me.is_some() && author == me
        };
        let (mut default_list, mut my_list, mut active_list, mut stale_list) = (vec![], vec![], vec![], vec![]);
        for b in filtered {
            if b.name == self.default_branch {
                default_list.push(b);
            } else {
                let stale = b
                    .target
                    .as_ref()
                    .and_then(|t| time::parse(&t.committed_date))
                    .is_some_and(|ts| now - ts > STALE_SECONDS);
                if is_mine(b) {
                    my_list.push(b);
                } else if stale {
                    stale_list.push(b);
                } else {
                    active_list.push(b);
                }
            }
        }

        let rows = |items: &[&GqlBranch], from: usize, cx: &mut Context<Self>| -> Vec<AnyElement> {
            items.iter().enumerate().map(|(i, b)| self.branch_row(b, from + i, now, cx)).collect()
        };
        let section = |title: &'static str, count: usize, rows: Vec<AnyElement>| -> Option<AnyElement> {
            (count > 0).then(|| {
                vstack(0.)
                    .mb(px(16.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .overflow_hidden()
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(9.))
                            .bg(color(p.bg_muted))
                            .border_b_1()
                            .border_color(color(p.border_default))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(hstack(8.).child(title).child(counter(count, p))),
                    )
                    // The last line lies under the box's own.
                    .child(vstack(0.).w_full().mb(px(-1.)).children(rows))
                    .into_any_element()
            })
        };

        let mut lists = vec![section("Default", default_list.len(), rows(&default_list, 0, cx))];
        let gone: Vec<_> = self.deleted_rows(cx).into_iter().map(IntoElement::into_any_element).collect();
        lists.push(section("Deleted just now", gone.len(), gone));
        for (title, items, from) in [
            ("Your branches", &my_list, 1000),
            ("Active branches", &active_list, 2000),
            ("Stale branches", &stale_list, 3000),
        ] {
            lists.push(section(title, items.len(), rows(items, from, cx)));
        }
        let lists: Vec<AnyElement> = lists.into_iter().flatten().collect();

        let body: AnyElement = if self.branches.is_empty() {
            let base = if self.default_branch.is_empty() { "HEAD" } else { &self.default_branch };
            let key = wants::branches(&self.repo, base).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box(
                self.account,
                &state,
                "No branches found.",
                Rc::new(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                }),
                cx,
            )
        } else {
            div()
                .id("branches-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(8.))
                .pb(px(32.))
                .child(
                    page_column(window)
                        .child(
                            hstack(8.)
                                .mb(px(16.))
                                .child(
                                    div().flex_1().child(
                                        Input::new(&self.filter)
                                            .aria_label("Filter branches")
                                            .prefix(octicon(Octicon::Search, p.fg_muted)),
                                    ),
                                )
                                .when(self.may_change(cx), |d| d.child(self.new_branch_button(cx))),
                        )
                        .children(lists),
                )
                .into_any_element()
        };

        div()
            .id("branches-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(page_heading("Branches", "", window, cx))
            .child(body)
    }
}

// ---------------------------------------------------------------------------
// TagsPage
// ---------------------------------------------------------------------------

pub struct TagsPage {
    account: u64,
    repo: String,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    tags: Vec<TagItem>,
    filter: Entity<InputState>,
    focus: FocusHandle,
}

impl TagsPage {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter tags…"));
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            keys: HashSet::new(),
            repo_info: None,
            tags: vec![],
            filter,
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::tags(&self.repo), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();
        let key = wants::tags(&self.repo).key();
        if let Ok(Some(list)) = store.list::<TagItem>(self.account, &key) {
            self.tags = list;
        }
        cx.notify();
    }
}

impl Focusable for TagsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for TagsPage {
    fn title(&self, _: &App) -> SharedString {
        format!("Tags · {}", self.repo.split('/').next_back().unwrap_or(&self.repo)).into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Tags", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Tag, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Tags(self.repo.clone()))
    }
}

impl Render for TagsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let needle = self.filter.read(cx).value().to_lowercase();
        let account = self.account;

        let body: AnyElement = if self.tags.is_empty() {
            let key = wants::tags(&self.repo).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box(
                self.account,
                &state,
                "This repository has no tags.",
                Rc::new(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                }),
                cx,
            )
        } else {
            let rows: Vec<AnyElement> = self
                .tags
                .iter()
                .filter(|t| needle.is_empty() || t.name.to_lowercase().contains(&needle))
                .enumerate()
                .map(|(i, t)| {
                    let code_route = Route::Code { repo: self.repo.clone(), rev: t.name.clone(), path: String::new() };
                    let commit_route = Route::Commit { repo: self.repo.clone(), sha: t.commit.sha.clone() };
                    let zip = t.zipball_url.clone();
                    hstack(10.)
                        .id(("tag-row", i))
                        .role(Role::ListItem)
                        .aria_label(t.name.clone())
                        .w_full()
                        .px(px(16.))
                        .h(row_height(48., 36., cx))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(octicon(Octicon::Tag, p.fg_muted))
                        .child(
                            div()
                                .id(("tag-open", i))
                                .role(Role::Link)
                                .aria_label(format!("Browse tag {}", t.name))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(|s| s.text_color(color(p.fg_link)))
                                .on_click(move |e, _, cx| {
                                    let r = code_route.clone();
                                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                                })
                                .child(t.name.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .id(("tag-sha", i))
                                .role(Role::Link)
                                .aria_label(format!("Commit {}", short_sha(&t.commit.sha)))
                                .font_family(cx.look().code_font.clone())
                                .text_size(px(12.))
                                .text_color(color(p.fg_muted))
                                .cursor_pointer()
                                .hover(|s| s.text_color(color(p.fg_link)))
                                .on_click(move |e, _, cx| {
                                    let r = commit_route.clone();
                                    hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                                })
                                .child(short_sha(&t.commit.sha).to_string()),
                        )
                        .when(!zip.is_empty(), |d| {
                            d.child(
                                Button::new(("tag-zip", i))
                                    .small()
                                    .ghost()
                                    .icon(Octicon::Download)
                                    .label("zip")
                                    .on_click(move |_, _, cx| cx.open_url(&zip)),
                            )
                        })
                        .into_any_element()
                })
                .collect();

            div()
                .id("tags-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(8.))
                .pb(px(32.))
                .child(
                    page_column(window)
                        .child(
                            div().mb(px(16.)).child(
                                Input::new(&self.filter)
                                    .aria_label("Filter tags")
                                    .prefix(octicon(Octicon::Search, p.fg_muted)),
                            ),
                        )
                        .child(
                            div()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(color(p.border_default))
                                .overflow_hidden()
                                .child(vstack(0.).w_full().mb(px(-1.)).children(rows)),
                        ),
                )
                .into_any_element()
        };

        div()
            .id("tags-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(releases_or_tags(self.account, &self.repo, true, window))
            .child(body)
    }
}

// ---------------------------------------------------------------------------
// ReleasesPage
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum ReleaseRow {
    Head(usize),
    Block(usize, usize),
    Assets(usize),
}

pub struct ReleasesPage {
    account: u64,
    repo: String,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    releases: Vec<Release>,
    blocks: Vec<Vec<Block>>,
    rows: Vec<ReleaseRow>,
    folds: HashSet<Fold>,
    list: ListState,
    focus: FocusHandle,
}

impl ReleasesPage {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            keys: HashSet::new(),
            repo_info: None,
            releases: vec![],
            blocks: vec![],
            rows: vec![],
            folds: HashSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::releases(&self.repo), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();
        let key = wants::releases(&self.repo).key();
        if let Ok(Some(list)) = store.list::<Release>(self.account, &key) {
            let blocks: Vec<Vec<Block>> = list
                .iter()
                .map(|r| {
                    if let Some(html) = &r.body_html
                        && !html.is_empty()
                    {
                        render::html::parse(html)
                    } else if let Some(body) = &r.body
                        && !body.is_empty()
                    {
                        render::html::parse(&format!("<p>{}</p>", body.replace('&', "&amp;").replace('<', "&lt;")))
                    } else {
                        vec![]
                    }
                })
                .collect();
            let mut rows = Vec::new();
            for (i, b) in blocks.iter().enumerate() {
                rows.push(ReleaseRow::Head(i));
                for j in 0..b.len() {
                    rows.push(ReleaseRow::Block(i, j));
                }
                rows.push(ReleaseRow::Assets(i));
            }
            self.releases = list;
            self.blocks = blocks;
            self.list.reset(rows.len());
            self.rows = rows;
        }
        cx.notify();
    }

    fn row(&self, index: usize, now: i64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).copied() else { return div().into_any_element() };
        let p = cx.palette();
        let account = self.account;
        let latest_idx = self.releases.iter().position(|r| !r.draft && !r.prerelease);

        let inner = match row {
            ReleaseRow::Head(i) => {
                let r = &self.releases[i];
                let title = r.name.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| r.tag_name.clone());
                let when = r.published_at.as_deref().unwrap_or(&r.created_at);
                let who = r.author.as_ref().map(|u| u.login.clone()).unwrap_or_default();
                let pic = r.author.as_ref().map(|u| u.avatar_url.clone()).unwrap_or_default();
                let tag_route = Route::Code { repo: self.repo.clone(), rev: r.tag_name.clone(), path: String::new() };
                vstack(8.)
                    .mt(px(if i == 0 { 8. } else { 0. }))
                    .px(px(16.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .rounded_t(px(6.))
                    .child(
                        hstack(8.)
                            .child(strong(title).flex_initial().min_w_0().text_size(px(24.)).line_height(px(32.)))
                            .when(latest_idx == Some(i), |d| {
                                d.child(tag("Latest", p.fg_success, p.border_success_muted))
                            })
                            .when(r.prerelease, |d| {
                                d.child(tag("Pre-release", p.fg_attention, p.border_attention_muted))
                            })
                            .when(r.draft, |d| d.child(tag("Draft", p.fg_muted, p.border_default))),
                    )
                    .child(
                        hstack(8.)
                            .pb(px(16.))
                            .border_b_1()
                            .border_color(color(p.border_muted))
                            .text_color(color(p.fg_muted))
                            .child(avatar(account, &pic, 20., cx))
                            .when(!who.is_empty(), |d| d.child(login(account, &who)))
                            .child(format!("released {}", time::ago(when, now)))
                            .child("·")
                            .child(
                                hstack(4.)
                                    .id(("rel-tag", i))
                                    .role(Role::Link)
                                    .aria_label(format!("Tag {}", r.tag_name))
                                    .cursor_pointer()
                                    .text_color(color(p.fg_link))
                                    .on_click(move |e, _, cx| {
                                        let rt = tag_route.clone();
                                        hub(cx)
                                            .clone()
                                            .update(cx, |h, cx| h.open(account, rt, e.modifiers().platform, cx));
                                    })
                                    .child(octicon(Octicon::Tag, p.fg_muted))
                                    .child(r.tag_name.clone()),
                            ),
                    )
                    .into_any_element()
            }
            ReleaseRow::Block(i, b) => {
                let Some(block) = self.blocks.get(i).and_then(|bs| bs.get(b)) else { return div().into_any_element() };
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
                let room = page_room(window) - 34.;
                let mut draw = Draw::new(account, 100 + i as u64, &self.folds, on_fold, room)
                    .document()
                    .at(b, ((i as u64) << 16) | b as u64);
                div()
                    .id(("rel-block", (i << 16) | b))
                    .w_full()
                    .px(px(16.))
                    .pt(px(if b == 0 { 16. } else { 0. }))
                    .pb(px(16.))
                    .bg(color(p.bg_default))
                    .border_l_1()
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .flex()
                    .flex_col()
                    .child(draw.block(block, Some(window), cx))
                    .into_any_element()
            }
            ReleaseRow::Assets(i) => {
                let r = &self.releases[i];
                let assets: Vec<AnyElement> = r
                    .assets
                    .iter()
                    .enumerate()
                    .map(|(ai, a)| {
                        let url = a.browser_download_url.clone();
                        hstack(8.)
                            .id(("asset", (i << 16) | ai))
                            .role(Role::Link)
                            .aria_label(format!("Download {}", a.name))
                            .w_full()
                            .px(px(16.))
                            .h(row_height(40., 32., cx))
                            .border_t_1()
                            .border_color(color(p.border_muted))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                            .on_click(move |_, _, cx| cx.open_url(&url))
                            .child(octicon(Octicon::Package, p.fg_muted))
                            .child(
                                div().flex_1().min_w_0().truncate().text_color(color(p.fg_link)).child(a.name.clone()),
                            )
                            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format_bytes(a.size)))
                            .into_any_element()
                    })
                    .collect();

                let has_assets = !assets.is_empty();
                div()
                    .w_full()
                    .mb(px(16.))
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .rounded_b(px(6.))
                    .overflow_hidden()
                    .when(has_assets, |d| {
                        d.child(
                            div()
                                .px(px(16.))
                                .py(px(9.))
                                .border_t_1()
                                .border_color(color(p.border_default))
                                .child(hstack(8.).child(strong("Assets")).child(counter(assets.len(), p))),
                        )
                        .children(assets)
                    })
                    .when(!has_assets, |d| d.h(px(8.)))
                    .into_any_element()
            }
        };

        div().id(("rel-row", index)).w_full().child(page_row(window, inner)).into_any_element()
    }
}

impl Focusable for ReleasesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ReleasesPage {
    fn title(&self, _: &App) -> SharedString {
        format!("Releases · {}", self.repo.split('/').next_back().unwrap_or(&self.repo)).into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Releases", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Tag, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Releases(self.repo.clone()))
    }
}

impl Render for ReleasesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let body: AnyElement = if self.releases.is_empty() {
            let key = wants::releases(&self.repo).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box(
                self.account,
                &state,
                "This repository has no releases.",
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
            let rows =
                list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.row(i, now, window, cx)))
                    .size_full();
            let (view, account) = (cx.entity(), self.account);
            let between: TextBetween = Rc::new(move |from, to, cx| {
                let this = view.read(cx);
                let mut texts = vec![];
                for (i, blocks) in this.blocks.iter().enumerate() {
                    // Only this release's part of the way.
                    let (low, high) = ((i as u64) << 16, (i as u64) << 16 | blocks.len() as u64);
                    let (from, to) = (from.max(low << PART), to.min(high << PART));
                    if from < to {
                        texts.extend(text_between(from, to, cx, |at| {
                            let b = (at & 0xffff) as usize;
                            let draw =
                                Draw::new(account, 100 + i as u64, &this.folds, Rc::new(|_, _, _| {}), 0.).document();
                            Some((draw.at(b, at), blocks.get(b)?))
                        }));
                    }
                }
                texts
            });
            let rows = keep_selection("releases", between, rows);
            div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list)).into_any_element()
        };

        div()
            .id("releases-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(releases_or_tags(self.account, &self.repo, false, window))
            .child(body)
    }
}
