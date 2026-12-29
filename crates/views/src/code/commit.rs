//! Single commit page: message, author, parents, stats, and file diffs via `PatchList`.

use std::{collections::HashSet, rc::Rc};

use github::{
    code::{CommitChecks, CommitFull, CommitVerification, CommitVerificationRow, parse_commit_checks},
    lists::CheckState,
    models::Repository,
};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants};
use ui::{ActiveLook, Button, ContextMenuExt, Octicon, color, menu_item, time};

use super::{FRESH, Next, Previous, Refresh, commit_marks, commit_talk::Talking, max_age_for, short_sha, state_box};
use crate::{
    Page, Route, autolink, avatar,
    bits::{author, gutter, hstack, line_counts, vstack},
    hub,
    patch::PatchList,
};

pub struct CommitPage {
    pub(super) account: u64,
    pub(super) repo: String,
    sha: String,
    pub(super) keys: HashSet<String>,
    pub(super) repo_info: Option<Repository>,
    pub(super) commit: Option<CommitFull>,
    checks: Option<CommitChecks>,
    verification: Option<CommitVerification>,
    open_sig: bool,
    pub(super) patches: Entity<PatchList>,
    pub(super) talk: Talking,
    focus: FocusHandle,
}

impl CommitPage {
    pub fn new(account: u64, repo: String, sha: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            Change::Outbox(acc) if *acc == this.account => this.look_at_outbox(cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();

        let repo_name = repo.clone();
        let mut this = Self {
            account,
            repo,
            sha,
            keys: HashSet::new(),
            repo_info: None,
            commit: None,
            checks: None,
            verification: None,
            open_sig: false,
            patches,
            talk: Talking::new(account, &repo_name, window, cx),
            focus: cx.focus_handle(),
        };
        this.connect_talk(cx);
        this.reload(cx);
        this.ask(max_age_for(&this.sha), cx);
        this
    }

    pub(super) fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::commit(&self.repo, &self.sha), max_age, cx);
        let full_sha = self.commit.as_ref().map_or(self.sha.as_str(), |c| c.sha.as_str());
        if wants::is_full_sha(full_sha) {
            self.want(wants::commit_checks(&self.repo, &[full_sha.to_string()]), max_age.min(FRESH), cx);
        }
        self.ask_talk(max_age.min(FRESH), cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();

        let key = wants::commit(&self.repo, &self.sha).key();
        if let Ok(Some(commit)) = store.page_as::<CommitFull>(self.account, &key) {
            let files = commit.files.clone();
            self.verification = store
                .page_as::<CommitVerificationRow>(self.account, &key)
                .ok()
                .flatten()
                .and_then(CommitVerificationRow::into_verification)
                .or_else(|| {
                    commit.commit.verification.as_ref().map(|v| CommitVerification {
                        verified: v.verified,
                        reason: v.reason.clone(),
                        signature: None,
                        verified_at: None,
                    })
                });
            self.commit = Some(commit);
            self.patches.update(cx, |p, cx| p.set_files(files, cx));
        }
        let full_sha = self.commit.as_ref().map_or(self.sha.as_str(), |c| c.sha.as_str()).to_string();
        if wants::is_full_sha(&full_sha) {
            let want = wants::commit_checks(&self.repo, std::slice::from_ref(&full_sha));
            let checks_key = want.key();
            if let Ok(Some(val)) = store.page_as::<serde_json::Value>(self.account, &checks_key) {
                self.checks = parse_commit_checks(&val, 1).remove(&full_sha);
                if self.checks.is_some_and(|c| c.state == CheckState::Running) {
                    self.want(want, FRESH, cx);
                }
            } else if !self.keys.contains(&checks_key) {
                self.want(want, FRESH, cx);
            }
        }
        self.reload_talk(cx);
        cx.notify();
    }

    fn summary_card(&self, commit: &CommitFull, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let sig_badge = self.verification.as_ref().and_then(|v| {
            commit_marks::signature_badge(
                "commit-summary-sig",
                v,
                self.open_sig,
                false,
                cx.listener(|this, _, _, cx| {
                    this.open_sig = !this.open_sig;
                    cx.notify();
                }),
                cx.listener(|this, _, _, cx| {
                    this.open_sig = false;
                    cx.notify();
                }),
                cx,
            )
        });
        let checks = self.checks.map(|ch| commit_marks::checks_badge("commit-summary-checks", ch, cx));
        let browse_route = Route::Code { repo: self.repo.clone(), rev: commit.sha.clone(), path: String::new() };
        let sha_copy = commit.sha.clone();
        let short = short_sha(&sha_copy).to_owned();
        let stats = commit.stats.as_ref();
        let file_count = commit.files.len();

        let parents: Vec<AnyElement> = commit
            .parents
            .iter()
            .enumerate()
            .map(|(i, parent)| {
                let route = Route::Commit { repo: self.repo.clone(), sha: parent.sha.clone() };
                let url: SharedString = route.url().into();
                let short = short_sha(&parent.sha).to_string();
                let range = 0..short.len();
                let r = route.clone();
                div()
                    .id(("parent", i))
                    .role(Role::Link)
                    .aria_label(format!("Parent commit {}", short_sha(&parent.sha)))
                    .font_family(cx.look().code_font.clone())
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .child(ui::RichText::plain(("parent-sha", i), i as u64, short).with_links(
                        std::rc::Rc::from([(range, url)]),
                        std::rc::Rc::new(move |_, background, _, cx| {
                            let r = r.clone();
                            hub(cx).clone().update(cx, |h, cx| h.open(account, r, background, cx));
                        }),
                    ))
                    .into_any_element()
            })
            .collect();

        vstack(8.)
            .flex_none()
            .mx(gutter(window))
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
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .line_height(px(32.))
                            .child(autolink::plain("commit-title", commit.title().into(), account, &self.repo, cx))
                            .flex_1()
                            .min_w_0(),
                    )
                    .children(self.clone_menu(cx))
                    .child(Button::new("browse-files").small().label("Browse files").on_click(move |e, _, cx| {
                        let r = browse_route.clone();
                        hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().secondary(cx), cx));
                    })),
            )
            .when_some(commit.description(), |d, body| {
                d.child(
                    div()
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(autolink::plain("commit-text", body.into(), account, &self.repo, cx)),
                )
            })
            .child(
                hstack(10.)
                    .text_color(color(p.fg_muted))
                    .child(avatar(account, &pic, 20., cx))
                    .child(author(account, commit.author.as_ref(), &who))
                    .child(format!("committed {when}"))
                    .children(sig_badge)
                    .children(checks)
                    .child(div().flex_1())
                    .when(!parents.is_empty(), |d| d.child(hstack(4.).child("parent").children(parents)))
                    .child(
                        div()
                            .id("commit-full-sha")
                            .role(Role::Button)
                            .aria_label("Copy commit SHA")
                            .h(px(28.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                            .text_size(px(12.))
                            .font_family(cx.look().code_font.clone())
                            .on_click(move |_, window, cx| ui::copy_text(sha_copy.clone(), window, cx))
                            .child(short_sha(&commit.sha).to_string())
                            .context_menu(move |menu, _, _| {
                                let short = short.clone();
                                menu.item(menu_item("Copy short SHA", Octicon::Copy).on_click(move |_, window, cx| {
                                    ui::copy_text(short.clone(), window, cx);
                                }))
                            }),
                    ),
            )
            .children(self.whereabouts(cx))
            .child(
                hstack(8.)
                    .pt(px(12.))
                    .mt(px(4.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let body: AnyElement = match &self.commit {
            Some(commit) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.summary_card(commit, window, cx))
                .children(self.trouble(window, cx))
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
            .on_action(cx.listener(|this, _: &super::SendComment, window, cx| this.send_focused(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(body)
    }
}
