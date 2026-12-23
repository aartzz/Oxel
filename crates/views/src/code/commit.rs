//! Single commit page: message, author, parents, stats, and file diffs via `PatchList`.

use std::{collections::HashSet, rc::Rc};

use github::{code::CommitFull, models::Repository};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants};
use ui::{ActiveLook, Button, Octicon, Sizable, color, time};

use super::{FRESH, Next, Previous, Refresh, RepoTab, max_age_for, repo_header, short_sha, state_box};
use crate::{
    Page, Route, avatar,
    bits::{hstack, line_counts, strong, tag, vstack},
    hub,
    patch::PatchList,
};

pub struct CommitPage {
    account: u64,
    repo: String,
    sha: String,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    commit: Option<CommitFull>,
    patches: Entity<PatchList>,
    focus: FocusHandle,
}

impl CommitPage {
    pub fn new(account: u64, repo: String, sha: String, cx: &mut Context<Self>) -> Self {
        let open_repo = repo.clone();
        let open_sha = sha.clone();
        let on_open = Rc::new(move |path: &str, bg: bool, cx: &mut App| {
            let route = Route::Code { repo: open_repo.clone(), rev: open_sha.clone(), path: path.to_string() };
            hub(cx).clone().update(cx, |h, cx| h.open(account, route, bg, cx));
        });
        let patches = cx.new(|_| PatchList::new(Some(on_open)));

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
            sha,
            keys: HashSet::new(),
            repo_info: None,
            commit: None,
            patches,
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(max_age_for(&this.sha), cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::commit(&self.repo, &self.sha), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();

        let key = wants::commit(&self.repo, &self.sha).key();
        if let Ok(Some(commit)) = store.page_as::<CommitFull>(self.account, &key) {
            let files = commit.files.clone();
            self.commit = Some(commit);
            self.patches.update(cx, |p, cx| p.set_files(files, cx));
        }
        cx.notify();
    }

    fn summary_card(&self, commit: &CommitFull, cx: &App) -> impl IntoElement {
        let p = cx.palette();
        let account = self.account;
        let who = commit
            .author
            .as_ref()
            .map(|u| u.login.clone())
            .or_else(|| commit.commit.author.as_ref().map(|a| a.name.clone()))
            .unwrap_or_default();
        let pic = commit.author.as_ref().map(|u| u.avatar_url.clone()).unwrap_or_default();
        let when = commit.commit.committer.as_ref().map(|a| time::ago(&a.date, time::now())).unwrap_or_default();
        let verified = commit.commit.verification.as_ref().is_some_and(|v| v.verified);
        let browse_route = Route::Code { repo: self.repo.clone(), rev: commit.sha.clone(), path: String::new() };
        let sha_copy = commit.sha.clone();
        let stats = commit.stats.as_ref();
        let file_count = commit.files.len();

        let parents: Vec<AnyElement> = commit
            .parents
            .iter()
            .enumerate()
            .map(|(i, parent)| {
                let route = Route::Commit { repo: self.repo.clone(), sha: parent.sha.clone() };
                div()
                    .id(("parent", i))
                    .role(Role::Link)
                    .aria_label(format!("Parent commit {}", short_sha(&parent.sha)))
                    .cursor_pointer()
                    .font_family(cx.look().code_font.clone())
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .on_click(move |e, _, cx| {
                        let r = route.clone();
                        hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                    })
                    .child(short_sha(&parent.sha).to_string())
                    .into_any_element()
            })
            .collect();

        vstack(8.)
            .flex_none()
            .mx(px(24.))
            .mt(px(16.))
            .p(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(
                hstack(8.)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(commit.title().to_string()),
                    )
                    .child(Button::new("browse-files").small().label("Browse files").on_click(move |e, _, cx| {
                        let r = browse_route.clone();
                        hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().platform, cx));
                    })),
            )
            .when_some(commit.description(), |d, body| {
                d.child(
                    div()
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(body.to_string()),
                )
            })
            .child(
                hstack(10.)
                    .pt(px(4.))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(avatar(account, &pic, 20., cx))
                    .child(strong(who))
                    .child(format!("committed {when}"))
                    .when(verified, |d| d.child(tag("Verified", p.fg_success, p.border_success_muted)))
                    .child(div().flex_1())
                    .when(!parents.is_empty(), |d| d.child(hstack(4.).child("parent").children(parents)))
                    .child(
                        div()
                            .id("commit-full-sha")
                            .role(Role::Button)
                            .aria_label("Copy commit SHA")
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .cursor_pointer()
                            .font_family(cx.look().code_font.clone())
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(sha_copy.clone()))
                            })
                            .child(short_sha(&commit.sha).to_string()),
                    ),
            )
            .child(
                hstack(8.)
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(format!("Showing {file_count} changed {}", if file_count == 1 { "file" } else { "files" }))
                    .when_some(stats, |d, s| d.child(line_counts(s.additions, s.deletions, p))),
            )
    }
}

impl Focusable for CommitPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for CommitPage {
    fn title(&self, _: &App) -> SharedString {
        match &self.commit {
            Some(c) => format!("{} · {}", short_sha(&c.sha), c.title()).into(),
            None => {
                format!("{} · {}", short_sha(&self.sha), self.repo.split('/').next_back().unwrap_or(&self.repo)).into()
            }
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · {}", self.repo.replace('/', " / "), short_sha(&self.sha)).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::GitCommit, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Commit { repo: self.repo.clone(), sha: self.sha.clone() })
    }
}

impl Render for CommitPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let body: AnyElement = match &self.commit {
            Some(commit) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.summary_card(commit, cx))
                .child(div().flex_1().min_h_0().child(self.patches.clone()))
                .into_any_element(),
            None => {
                let key = wants::commit(&self.repo, &self.sha).key();
                let state = hub(cx).read(cx).engine.page_state(self.account, &key);
                let view = cx.weak_entity();
                state_box(
                    self.account,
                    &state,
                    "Commit not found.",
                    Rc::new(move |cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.ask(0, cx);
                            cx.notify();
                        });
                    }),
                    cx,
                )
            }
        };

        div()
            .id("commit-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| {
                this.patches.update(cx, |p, cx| p.step_file(true, cx));
            }))
            .on_action(cx.listener(|this, _: &Previous, _, cx| {
                this.patches.update(cx, |p, cx| p.step_file(false, cx));
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(repo_header(self.account, &self.repo, self.repo_info.as_ref(), RepoTab::Commits, cx))
            .child(body)
    }
}
