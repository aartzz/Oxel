//! Comparing any two states of a clone in the History tab.

use std::ops::Range;

use git::{Branch, Compared, GitError, Head, Stash, Tag};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, Checkbox, Input, InputEvent, InputState, Octicon, Scrollbar, Spinner, color, octicon};

use super::{
    LocalPage, LocalTab,
    history::to_pull_files,
    util::{describe_git_error, next_question},
};
use crate::{
    bits::{hstack, icon_button, vstack},
    patch::PatchList,
};

const ROW_HEIGHT: f32 = 34.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SideKind {
    WorkingCopy,
    Branch,
    Tag,
    Stash,
    Commit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Side {
    pub target: Compared,
    pub label: String,
    pub kind: SideKind,
}

impl Side {
    pub(super) fn working_copy() -> Self {
        Self { target: Compared::Files, label: "Working copy".into(), kind: SideKind::WorkingCopy }
    }

    pub(super) fn branch(b: &Branch) -> Self {
        match &b.remote {
            Some(remote) => Self {
                target: Compared::Commit(format!("refs/remotes/{remote}/{}", b.name)),
                label: format!("{remote}/{}", b.name),
                kind: SideKind::Branch,
            },
            None => Self {
                target: Compared::Commit(format!("refs/heads/{}", b.name)),
                label: b.name.clone(),
                kind: SideKind::Branch,
            },
        }
    }

    pub(super) fn tag(t: &Tag) -> Self {
        Self { target: Compared::Commit(format!("refs/tags/{}", t.name)), label: t.name.clone(), kind: SideKind::Tag }
    }

    pub(super) fn stash(s: &Stash) -> Self {
        let label = if s.message.is_empty() { short_oid(&s.oid) } else { s.message.clone() };
        Self { target: Compared::Stash(s.oid.clone()), label, kind: SideKind::Stash }
    }

    pub(super) fn commit(oid: String) -> Self {
        let label = short_oid(&oid);
        Self { target: Compared::Commit(oid), label, kind: SideKind::Commit }
    }

    fn is_branch(&self) -> bool {
        self.kind == SideKind::Branch
    }

    fn is_commit_like(&self) -> bool {
        matches!(self.target, Compared::Commit(_))
    }

    fn icon(&self) -> Octicon {
        match self.kind {
            SideKind::WorkingCopy => Octicon::FileDiff,
            SideKind::Branch => Octicon::GitBranch,
            SideKind::Tag => Octicon::Tag,
            SideKind::Stash => Octicon::Archive,
            SideKind::Commit => Octicon::GitCommit,
        }
    }
}

fn short_oid(oid: &str) -> String {
    oid[..oid.len().min(7)].to_owned()
}

pub(super) fn is_hex_commit(text: &str) -> bool {
    (4..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub side: Side,
    pub display: String,
    pub detail: &'static str,
}

pub(super) fn filter_choices(query: &str, branches: &[Branch], tags: &[Tag], stashes: &[Stash]) -> Vec<Choice> {
    let trimmed = query.trim();
    let lower = trimmed.to_lowercase();
    let matches = |text: &str| lower.is_empty() || text.to_lowercase().contains(&lower);

    let mut out = Vec::new();
    let wc = Side::working_copy();
    if matches(&wc.label) {
        out.push(Choice { display: wc.label.clone(), side: wc, detail: "" });
    }
    for b in branches.iter().filter(|b| b.remote.is_none()) {
        if matches(&b.name) {
            let side = Side::branch(b);
            out.push(Choice { display: side.label.clone(), side, detail: "Branch" });
        }
    }
    for b in branches.iter().filter(|b| b.remote.is_some()) {
        let side = Side::branch(b);
        if matches(&side.label) {
            out.push(Choice { display: side.label.clone(), side, detail: "Remote" });
        }
    }
    for t in tags {
        if matches(&t.name) {
            let side = Side::tag(t);
            out.push(Choice { display: side.label.clone(), side, detail: "Tag" });
        }
    }
    for s in stashes {
        let side = Side::stash(s);
        if matches(&side.label) || (!lower.is_empty() && s.oid.to_lowercase().starts_with(&lower)) {
            out.push(Choice { display: side.label.clone(), side, detail: "Stash" });
        }
    }
    if is_hex_commit(trimmed) {
        let side = Side::commit(trimmed.to_owned());
        out.push(Choice { display: format!("Commit {trimmed}"), side, detail: "Commit" });
    }
    out
}

/// Picks the initial pair when opening Compare from the History toolbar.
pub(super) fn default_sides(head: Option<&Head>, default_branch: Option<&str>, branches: &[Branch]) -> (Side, Side) {
    let current = head.and_then(|h| {
        if let Some(name) = &h.branch {
            Some(Side {
                target: Compared::Commit(format!("refs/heads/{name}")),
                label: name.clone(),
                kind: SideKind::Branch,
            })
        } else {
            h.oid.as_ref().map(|oid| Side::commit(oid.clone()))
        }
    });
    let Some(current) = current else {
        return (Side::working_copy(), Side::working_copy());
    };

    let default_side = default_branch.and_then(|def| {
        branches
            .iter()
            .find(|b| b.remote.is_none() && b.name == def)
            .map(Side::branch)
            .filter(|s| s.target != current.target)
    });
    let upstream_side = head.and_then(|h| h.upstream.as_deref()).and_then(|up| {
        let (remote, name) = up.split_once('/')?;
        branches
            .iter()
            .find(|b| b.remote.as_deref() == Some(remote) && b.name == name)
            .map(Side::branch)
            .filter(|s| s.target != current.target)
    });
    let other_side = branches.iter().map(Side::branch).find(|s| s.target != current.target);

    match default_side.or(upstream_side).or(other_side) {
        Some(from) => (from, current),
        None => (current, Side::working_copy()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    From,
    To,
}

struct OpenChooser {
    which: Which,
    filter: Entity<InputState>,
    scroll: UniformListScrollHandle,
    choices: Vec<Choice>,
    _sub: Subscription,
}

pub(super) struct CompareView {
    from: Side,
    to: Side,
    since_split: bool,
    loading: bool,
    count: Option<usize>,
    error: Option<String>,
    patch_list: Entity<PatchList>,
    chooser: Option<OpenChooser>,
    seq: u64,
}

impl CompareView {
    pub(super) fn uses_working_copy(&self) -> bool {
        matches!(self.from.target, Compared::Files) || matches!(self.to.target, Compared::Files)
    }

    pub(super) fn has_open_chooser(&self) -> bool {
        self.chooser.is_some()
    }

    fn both_commits(&self) -> bool {
        self.from.is_commit_like() && self.to.is_commit_like()
    }

    fn effective_since_split(&self) -> bool {
        self.since_split && self.both_commits()
    }
}

impl LocalPage {
    pub(super) fn open_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.status.as_ref().map(|s| &s.head);
        let default_branch = self.form.info.default_branch.as_deref();
        let (from, to) = default_sides(head, default_branch, &self.branches);
        self.show_compare(from, to, window, cx);
    }

    pub(super) fn open_compare_with(&mut self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(LocalTab::History, window, cx);
        self.show_compare(Side::commit(oid), Side::working_copy(), window, cx);
    }

    fn show_compare(&mut self, from: Side, to: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.history.find = None;
        self.history.file = None;
        self.history.apply_patch = None;
        self.clear_find_results(cx);
        let since_split = from.is_branch() && to.is_branch();
        let patch_list = cx.new(|_| PatchList::new(None));
        self.history.compare = Some(CompareView {
            from,
            to,
            since_split,
            loading: true,
            count: None,
            error: None,
            patch_list,
            chooser: None,
            seq: 0,
        });
        self.focus.clone().focus(window, cx);
        self.run_compare(true, cx);
    }

    pub(super) fn close_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history.compare = None;
        self.reload_history(cx);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_compare_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cmp) = &mut self.history.compare {
            cmp.chooser = None;
            self.focus.clone().focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn reload_compare(&mut self, cx: &mut Context<Self>) {
        self.refilter_compare_chooser(cx);
        self.run_compare(false, cx);
    }

    fn run_compare(&mut self, clear: bool, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let Some(cmp) = &mut self.history.compare else { return };
        cmp.seq = next_question();
        let seq = cmp.seq;
        let from = cmp.from.target.clone();
        let to = cmp.to.target.clone();
        let since_split = cmp.effective_since_split();
        if clear {
            cmp.loading = true;
            cmp.error = None;
            cmp.count = None;
        }
        cx.notify();

        let context = crate::diff_look::current(cx).context;
        let work = cx.background_spawn(async move {
            let changes = repo.compare_with_context(&from, &to, since_split, context)?;
            Ok::<_, GitError>(to_pull_files(changes))
        });
        cx.spawn(async move |this, cx| {
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(cmp) = &mut this.history.compare else { return };
                if cmp.seq != seq {
                    return;
                }
                cmp.loading = false;
                match res {
                    Ok(files) => {
                        cmp.error = None;
                        cmp.count = Some(files.len());
                        let patch_list = cmp.patch_list.clone();
                        patch_list.update(cx, |list, cx| list.set_files(files, cx));
                    }
                    Err(err) => {
                        cmp.count = None;
                        cmp.error = Some(describe_git_error(&err).0);
                        let patch_list = cmp.patch_list.clone();
                        patch_list.update(cx, |list, cx| list.set_files(vec![], cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_compare_chooser(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let already =
            self.history.compare.as_ref().and_then(|c| c.chooser.as_ref()).is_some_and(|ch| ch.which == which);
        if already {
            self.close_compare_chooser(window, cx);
            return;
        }
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter branches, tags, stashes, or SHA…"));
        filter.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe_in(&filter, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.refilter_compare_chooser(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                let first = this
                    .history
                    .compare
                    .as_ref()
                    .and_then(|c| c.chooser.as_ref())
                    .and_then(|ch| ch.choices.first().map(|choice| (ch.which, choice.side.clone())));
                if let Some((which, side)) = first {
                    this.pick_compare_side(which, side, window, cx);
                }
            }
            _ => {}
        });
        let choices = filter_choices("", &self.branches, &self.tags, &self.stashes);
        if let Some(cmp) = &mut self.history.compare {
            cmp.chooser =
                Some(OpenChooser { which, filter, scroll: UniformListScrollHandle::new(), choices, _sub: sub });
        }
        cx.notify();
    }

    fn refilter_compare_chooser(&mut self, cx: &App) {
        let Some(cmp) = &mut self.history.compare else { return };
        let Some(ch) = &mut cmp.chooser else { return };
        let q = ch.filter.read(cx).value();
        ch.choices = filter_choices(&q, &self.branches, &self.tags, &self.stashes);
    }

    fn pick_compare_side(&mut self, which: Which, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cmp) = &mut self.history.compare else { return };
        match which {
            Which::From => cmp.from = side,
            Which::To => cmp.to = side,
        }
        cmp.chooser = None;
        self.focus.clone().focus(window, cx);
        self.run_compare(true, cx);
    }

    fn swap_compare_sides(&mut self, cx: &mut Context<Self>) {
        let Some(cmp) = &mut self.history.compare else { return };
        std::mem::swap(&mut cmp.from, &mut cmp.to);
        cmp.chooser = None;
        self.run_compare(true, cx);
    }

    pub(super) fn render_compare(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cmp = self.history.compare.as_ref()?;
        let p = cx.palette();
        let both_commits = cmp.both_commits();
        let since_split = cmp.since_split;

        let count_text = cmp.count.map(|n| match n {
            0 => "No files changed".to_owned(),
            1 => "1 file changed".to_owned(),
            n => format!("{n} files changed"),
        });

        let header = hstack(8.)
            .w_full()
            .flex_wrap()
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_default))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(self.render_side_chooser("From", Which::From, &cmp.from, cmp.chooser.as_ref(), cx))
            .child(icon_button("compare-swap", Octicon::ArrowSwitch, "Swap sides", p).on_click(cx.listener(
                |this, _, _, cx| {
                    this.swap_compare_sides(cx);
                },
            )))
            .child(self.render_side_chooser("To", Which::To, &cmp.to, cmp.chooser.as_ref(), cx))
            .when(both_commits, |d| {
                d.child(
                    Checkbox::new("compare-since-split")
                        .label("Only what is new in the second")
                        .checked(since_split)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            if let Some(cmp) = &mut this.history.compare {
                                cmp.since_split = *checked;
                                this.run_compare(true, cx);
                            }
                        })),
                )
            })
            .children(
                count_text.map(|text| div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)),
            )
            .child(div().flex_1())
            .child(icon_button("compare-close", Octicon::X, "Close compare", p).on_click(cx.listener(
                |this, _, window, cx| {
                    this.close_compare(window, cx);
                },
            )));

        let body: AnyElement = if cmp.loading {
            vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .child(div().text_color(color(p.fg_muted)).child("Comparing…"))
                .into_any_element()
        } else if let Some(err) = &cmp.error {
            vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .px(px(24.))
                .child(div().text_color(color(p.fg_danger)).child(err.clone()))
                .into_any_element()
        } else if cmp.count == Some(0) {
            vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .child(div().text_color(color(p.fg_muted)).child("Nothing differs."))
                .into_any_element()
        } else {
            div().flex_1().min_h_0().w_full().child(cmp.patch_list.clone()).into_any_element()
        };

        Some(vstack(0.).size_full().child(header).child(body).into_any_element())
    }

    fn render_side_chooser(
        &self,
        prefix: &'static str,
        which: Which,
        side: &Side,
        open: Option<&OpenChooser>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = cx.palette();
        let is_open = open.is_some_and(|ch| ch.which == which);
        let id = match which {
            Which::From => "compare-from",
            Which::To => "compare-to",
        };
        let popover = open.filter(|ch| ch.which == which).map(|ch| self.render_chooser_popover(ch, &side.target, cx));

        hstack(6.)
            .relative()
            .flex_none()
            .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(prefix))
            .child(ui::guard_menu_trigger(
                Button::new(id)
                    .small()
                    .max_w(px(200.))
                    .icon(side.icon())
                    .label(side.label.clone())
                    .dropdown_caret(true)
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if !ui::take_closed_trigger(e, window, cx) {
                            this.toggle_compare_chooser(which, window, cx);
                        }
                    })),
                is_open,
            ))
            .when(is_open, |d| d.children(popover))
    }

    fn render_chooser_popover(&self, ch: &OpenChooser, current: &Compared, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let count = ch.choices.len();
        let which = ch.which;
        let current = current.clone();
        let list_h = (count as f32 * ROW_HEIGHT).clamp(ROW_HEIGHT, 272.);

        let list_el: AnyElement = if count == 0 {
            div()
                .p(px(16.))
                .text_center()
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child("No matches")
                .into_any_element()
        } else {
            let rows =
                uniform_list(
                    match which {
                        Which::From => "compare-from-list",
                        Which::To => "compare-to-list",
                    },
                    count,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        let Some(cmp) = &this.history.compare else { return vec![] };
                        let Some(ch) = &cmp.chooser else { return vec![] };
                        let p = cx.palette();
                        range
                            .map(|i| {
                                let Some(choice) = ch.choices.get(i) else {
                                    return Empty.into_any_element();
                                };
                                let selected = choice.side.target == current;
                                let picked = choice.side.clone();
                                hstack(8.)
                                    .id(("cmp-choice", i))
                                    .role(Role::ListItem)
                                    .aria_label(choice.display.clone())
                                    .aria_selected(selected)
                                    .w_full()
                                    .h(px(ROW_HEIGHT))
                                    .px(px(10.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.pick_compare_side(which, picked.clone(), window, cx);
                                    }))
                                    .child(div().w(px(14.)).flex_none().when(selected, |d| {
                                        d.child(octicon(Octicon::Check, p.fg_accent).size(px(14.)))
                                    }))
                                    .child(octicon(choice.side.icon(), p.fg_muted).size(px(14.)))
                                    .child(div().flex_1().min_w_0().truncate().child(choice.display.clone()))
                                    .when(!choice.detail.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_size(px(12.))
                                                .text_color(color(p.fg_muted))
                                                .child(choice.detail),
                                        )
                                    })
                                    .into_any_element()
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&ch.scroll)
                .size_full();
            div()
                .relative()
                .w_full()
                .h(px(list_h))
                .child(rows)
                .child(Scrollbar::vertical(&ch.scroll))
                .into_any_element()
        };

        let box_el = div()
            .w(px(320.))
            .occlude()
            .rounded(px(8.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.close_compare_chooser(window, cx);
            }))
            .child(div().p(px(8.)).border_b_1().border_color(color(p.border_muted)).child(Input::new(&ch.filter)))
            .child(list_el);

        div()
            .absolute()
            .top(px(32.))
            .left_0()
            .child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(box_el)).with_priority(1))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{Side, SideKind, default_sides, filter_choices, is_hex_commit};
    use git::{Branch, Compared, Head, Stash, Tag};

    fn branch(name: &str, remote: Option<&str>, is_head: bool) -> Branch {
        Branch {
            name: name.into(),
            remote: remote.map(str::to_owned),
            oid: "1111111111111111111111111111111111111111".into(),
            upstream: None,
            ahead: 0,
            behind: 0,
            is_head,
            time: 0,
            subject: String::new(),
        }
    }

    fn head(branch: Option<&str>, upstream: Option<&str>, oid: Option<&str>) -> Head {
        Head {
            branch: branch.map(str::to_owned),
            oid: oid.map(str::to_owned),
            upstream: upstream.map(str::to_owned),
            ahead: 0,
            behind: 0,
        }
    }

    #[test]
    fn hex_commit_detection() {
        assert!(!is_hex_commit(""));
        assert!(!is_hex_commit("abc"));
        assert!(is_hex_commit("abcd"));
        assert!(is_hex_commit("0123456789abcdefABCDEF"));
        assert!(is_hex_commit(&"a".repeat(40)));
        assert!(!is_hex_commit(&"a".repeat(41)));
        assert!(!is_hex_commit("main"));
        assert!(!is_hex_commit("abcd123g"));
    }

    #[test]
    fn default_sides_prefers_default_then_upstream_then_other_then_working_copy() {
        let branches =
            vec![branch("topic", None, true), branch("main", None, false), branch("main", Some("origin"), false)];
        // Feature branch -> default branch vs current branch.
        let (from, to) = default_sides(Some(&head(Some("topic"), None, Some("aaaa"))), Some("main"), &branches);
        assert_eq!(from.target, Compared::Commit("refs/heads/main".into()));
        assert_eq!(to.target, Compared::Commit("refs/heads/topic".into()));

        // On main with upstream -> upstream vs main.
        let on_main = vec![branch("main", None, true), branch("main", Some("origin"), false)];
        let (from, to) =
            default_sides(Some(&head(Some("main"), Some("origin/main"), Some("aaaa"))), Some("main"), &on_main);
        assert_eq!(from.target, Compared::Commit("refs/remotes/origin/main".into()));
        assert_eq!(to.target, Compared::Commit("refs/heads/main".into()));

        // No default or upstream, another branch exists -> first other branch vs current.
        let two = vec![branch("topic", None, true), branch("dev", None, false)];
        let (from, to) = default_sides(Some(&head(Some("topic"), None, Some("aaaa"))), None, &two);
        assert_eq!(from.target, Compared::Commit("refs/heads/dev".into()));
        assert_eq!(to.target, Compared::Commit("refs/heads/topic".into()));

        // Only one branch -> current branch vs working copy.
        let only = vec![branch("main", None, true)];
        let (from, to) = default_sides(Some(&head(Some("main"), None, Some("aaaa"))), Some("main"), &only);
        assert_eq!(from.target, Compared::Commit("refs/heads/main".into()));
        assert_eq!(to, Side::working_copy());
    }

    #[test]
    fn choices_filter_and_full_ref_names() {
        let branches = vec![branch("main", None, true), branch("feature", Some("origin"), false)];
        let tags = vec![Tag {
            name: "v1.0".into(),
            oid: "2222".into(),
            object: "2222".into(),
            message: None,
            signed: false,
            time: 0,
        }];
        let stashes = vec![Stash { index: 0, oid: "3333aaaa".into(), message: "WIP: draft".into(), time: 0 }];

        let all = filter_choices("", &branches, &tags, &stashes);
        let targets: Vec<_> = all.iter().map(|c| &c.side.target).collect();
        assert_eq!(
            targets,
            vec![
                &Compared::Files,
                &Compared::Commit("refs/heads/main".into()),
                &Compared::Commit("refs/remotes/origin/feature".into()),
                &Compared::Commit("refs/tags/v1.0".into()),
                &Compared::Stash("3333aaaa".into()),
            ]
        );

        let filtered = filter_choices("DRAFT", &branches, &tags, &stashes);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].side.target, Compared::Stash("3333aaaa".into()));
        assert_eq!(filtered[0].display, "WIP: draft");

        let hex = filter_choices("deadbeef", &branches, &tags, &stashes);
        assert_eq!(hex.len(), 1);
        assert_eq!(hex[0].display, "Commit deadbeef");
        assert_eq!(hex[0].side.target, Compared::Commit("deadbeef".into()));
        assert_eq!(hex[0].side.kind, SideKind::Commit);
    }
}
