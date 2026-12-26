//! Compare page: base...head pickers, ahead/behind summary, commits list, and file diffs via `PatchList`.

use std::{collections::HashSet, rc::Rc};

use github::{
    code::{BranchSummary, CompareResult},
    models::Repository,
};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants};
use ui::{ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, color, octicon, time};

use super::{FRESH, Next, Previous, Refresh, short_sha, state_box};
use crate::{
    Page, Route, avatar,
    bits::{author, counter, gutter, hstack, page_row, row_height, vstack},
    cards::{self, Subject},
    hub,
    patch::PatchList,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompareTab {
    Files,
    Commits,
}

fn split_range(range: &str) -> (String, String) {
    if let Some((a, b)) = range.split_once("...") {
        (a.to_string(), b.to_string())
    } else if let Some((a, b)) = range.split_once("..") {
        (a.to_string(), b.to_string())
    } else {
        (range.to_string(), String::new())
    }
}

pub struct ComparePage {
    account: u64,
    repo: String,
    base: String,
    head: String,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    branches: Vec<BranchSummary>,
    result: Option<CompareResult>,
    tab: CompareTab,
    patches: Entity<PatchList>,
    focus: FocusHandle,
}

impl ComparePage {
    pub fn new(account: u64, repo: String, range: String, cx: &mut Context<Self>) -> Self {
        let (base, head) = split_range(&range);
        let open_repo = repo.clone();
        let open_head = head.clone();
        let on_open = Rc::new(move |path: &str, bg: bool, cx: &mut App| {
            let route = Route::Code { repo: open_repo.clone(), rev: open_head.clone(), path: path.to_string() };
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
            base,
            head,
            keys: HashSet::new(),
            repo_info: None,
            branches: vec![],
            result: None,
            tab: CompareTab::Files,
            patches,
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn range(&self) -> String {
        if self.base.is_empty() || self.head.is_empty() {
            String::new()
        } else {
            format!("{}...{}", self.base, self.head)
        }
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), FRESH, cx);
        self.want(wants::branches_rest(&self.repo), FRESH, cx);
        let range = self.range();
        if !range.is_empty() {
            self.want(wants::compare(&self.repo, &range), max_age, cx);
        }
    }

    fn set_refs(&mut self, base: String, head: String, cx: &mut Context<Self>) {
        self.base = base;
        self.head = head;
        self.result = None;
        self.patches.update(cx, |p, cx| p.set_files(vec![], cx));
        self.reload(cx);
        self.ask(FRESH, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();
        if self.base.is_empty()
            && let Some(info) = &self.repo_info
            && !info.default_branch.is_empty()
        {
            self.base = info.default_branch.clone();
        }

        let br_key = wants::branches_rest(&self.repo).key();
        if let Ok(Some(list)) = store.list::<BranchSummary>(self.account, &br_key) {
            if self.head.is_empty()
                && let Some(other) = list.iter().find(|b| b.name != self.base)
            {
                self.head = other.name.clone();
                let range = self.range();
                if !range.is_empty() {
                    self.want(wants::compare(&self.repo, &range), FRESH, cx);
                }
            }
            self.branches = list;
        }

        let range = self.range();
        if !range.is_empty() {
            let cmp_key = wants::compare(&self.repo, &range).key();
            if let Ok(Some(res)) = store.page_as::<CompareResult>(self.account, &cmp_key) {
                let files = res.files.clone();
                self.result = Some(res);
                self.patches.update(cx, |p, cx| p.set_files(files, cx));
            }
        }
        cx.notify();
    }

    fn picker_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let branches: Vec<String> = self.branches.iter().map(|b| b.name.clone()).collect();
        let base_cur = self.base.clone();
        let head_cur = self.head.clone();
        let view_base = cx.weak_entity();
        let view_head = cx.weak_entity();
        let branches_base = branches.clone();
        let branches_head = branches;

        let base_menu = Button::new("compare-base")
            .icon(Octicon::GitBranch)
            .label(if base_cur.is_empty() { "base: …".into() } else { format!("base: {base_cur}") })
            .dropdown_menu(move |mut menu, _, _| {
                for name in &branches_base {
                    let view = view_base.clone();
                    let pick = name.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(*name == base_cur).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.set_refs(pick.clone(), this.head.clone(), cx));
                        },
                    ));
                }
                menu
            });

        let head_menu = Button::new("compare-head")
            .icon(Octicon::GitBranch)
            .label(if head_cur.is_empty() { "compare: …".into() } else { format!("compare: {head_cur}") })
            .dropdown_menu(move |mut menu, _, _| {
                for name in &branches_head {
                    let view = view_head.clone();
                    let pick = name.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(*name == head_cur).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.set_refs(this.base.clone(), pick.clone(), cx));
                        },
                    ));
                }
                menu
            });

        hstack(8.)
            .flex_none()
            .px(gutter(window))
            .py(px(12.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(octicon(Octicon::GitCompare, p.fg_muted))
            .child(base_menu)
            .child(div().text_color(color(p.fg_muted)).child("←"))
            .child(head_menu)
            .child(Button::new("compare-swap").ghost().label("Swap").on_click(cx.listener(|this, _, _, cx| {
                let (b, h) = (this.head.clone(), this.base.clone());
                this.set_refs(b, h, cx);
            })))
            .child(div().flex_1())
            .when_some(self.result.as_ref(), |d, res| {
                let can_pr = res.ahead_by > 0 && !self.range().is_empty();
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(format!("{} ahead · {} behind", res.ahead_by, res.behind_by)),
                )
                .when(can_pr, |d| {
                    d.child(Button::new("compare-create-pr").primary().label("Create pull request").on_click(
                        cx.listener(|this, e: &ClickEvent, _, cx| {
                            let route = Route::NewPull { repo: this.repo.clone(), range: this.range() };
                            let account = this.account;
                            hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().secondary(cx), cx));
                        }),
                    ))
                })
            })
    }

    fn commits_view(&self, res: &CompareResult, window: &Window, cx: &App) -> AnyElement {
        let p = cx.palette();
        let now = time::now();
        let account = self.account;
        let rows: Vec<AnyElement> = res
            .commits
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let who = c
                    .author
                    .as_ref()
                    .map(|u| u.login.clone())
                    .or_else(|| c.commit.author.as_ref().map(|a| a.name.clone()))
                    .unwrap_or_default();
                let pic = c.author.as_ref().map(|u| u.avatar_url.clone()).unwrap_or_default();
                let when = c.commit.committer.as_ref().map(|a| time::ago(&a.date, now)).unwrap_or_default();
                let route = Route::Commit { repo: self.repo.clone(), sha: c.sha.clone() };
                hstack(10.)
                    .id(("cmp-commit", i))
                    .role(Role::ListItem)
                    .aria_label(c.title().to_string())
                    .w_full()
                    .px(px(16.))
                    .py(row_height(10., 5., cx))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(move |e, _, cx| {
                        let r = route.clone();
                        hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().secondary(cx), cx));
                    })
                    .child(avatar(account, &pic, 20., cx))
                    .child(
                        vstack(2.)
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(c.title().to_string()))
                            .child(
                                hstack(6.)
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(author(self.account, c.author.as_ref(), &who))
                                    .child(format!("committed {when}")),
                            ),
                    )
                    .child(cards::pointed(
                        div()
                            .font_family(cx.look().code_font.clone())
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(short_sha(&c.sha).to_string()),
                        account,
                        Subject::Commit { repo: self.repo.clone(), rev: c.sha.clone() },
                    ))
                    .into_any_element()
            })
            .collect();

        div()
            .id("compare-commits-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py(px(16.))
            .child(page_row(
                window,
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .when(rows.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(20.))
                                .text_center()
                                .text_color(color(p.fg_muted))
                                .child("No commits between these refs."),
                        )
                    })
                    .children(rows),
            ))
            .into_any_element()
    }
}

impl Focusable for ComparePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ComparePage {
    fn title(&self, _: &App) -> SharedString {
        let short = self.repo.split('/').next_back().unwrap_or(&self.repo);
        let r = self.range();
        if r.is_empty() { format!("Compare · {short}").into() } else { format!("{r} · {short}").into() }
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Compare", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::GitCompare, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Compare { repo: self.repo.clone(), range: self.range() })
    }
}

impl Render for ComparePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let tab_btn = |id: &'static str, label: &'static str, count: usize, active: bool, target: CompareTab| {
            hstack(6.)
                .id(id)
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(active)
                .h(px(40.))
                .px(px(12.))
                .cursor_pointer()
                .border_b_2()
                .border_color(if active { color(p.underline_nav_border_active) } else { transparent_black() })
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!active, |d| d.text_color(color(p.fg_muted)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = target;
                    cx.notify();
                }))
                .child(label)
                .child(counter(count, p))
        };

        let body: AnyElement = match &self.result {
            Some(res) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    hstack(4.)
                        .flex_none()
                        .px(gutter(window))
                        .border_b_1()
                        .border_color(color(p.border_default))
                        .child(tab_btn(
                            "cmp-files",
                            "Files changed",
                            res.files.len(),
                            self.tab == CompareTab::Files,
                            CompareTab::Files,
                        ))
                        .child(tab_btn(
                            "cmp-commits",
                            "Commits",
                            res.commits.len(),
                            self.tab == CompareTab::Commits,
                            CompareTab::Commits,
                        )),
                )
                .child(match self.tab {
                    CompareTab::Files => div().flex_1().min_h_0().child(self.patches.clone()).into_any_element(),
                    CompareTab::Commits => self.commits_view(res, window, cx),
                })
                .into_any_element(),
            None => {
                let range = self.range();
                if range.is_empty() {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().text_color(color(p.fg_muted)).child("Choose a base and compare branch above."))
                        .into_any_element()
                } else {
                    let key = wants::compare(&self.repo, &range).key();
                    let state = hub(cx).read(cx).engine.page_state(self.account, &key);
                    let view = cx.weak_entity();
                    state_box(
                        self.account,
                        &state,
                        "Nothing to compare.",
                        Rc::new(move |cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.ask(0, cx);
                                cx.notify();
                            });
                        }),
                        cx,
                    )
                }
            }
        };

        div()
            .id("compare-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| {
                if this.tab == CompareTab::Files {
                    this.patches.update(cx, |p, cx| p.step_file(true, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Previous, _, cx| {
                if this.tab == CompareTab::Files {
                    this.patches.update(cx, |p, cx| p.step_file(false, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(self.picker_bar(window, cx))
            .child(body)
    }
}
