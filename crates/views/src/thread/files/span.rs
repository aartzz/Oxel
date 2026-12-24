//! Which commits the Files changed tab shows, and which lines and comments belong to them.

use github::models::CommitItem;
use gpui_kit::{prelude::*, *};
use render::reshape::Limits;
use sync::{Want, code, wants};
use ui::{Button, Disableable, DropdownMenu, PopupMenuItem};

use crate::thread::{
    Subject, ThreadPage,
    model::{LineThread, short},
};

/// All commits, or some that follow each other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Span {
    #[default]
    All,
    Some {
        /// The commit before the first one.
        base: String,
        /// Empty when that commit is gone, as after a force push.
        first: String,
        last: String,
        /// Picked as "new since my review".
        unseen: bool,
    },
}

impl Span {
    pub fn want(&self, subject: &Subject) -> Want {
        match self {
            Self::All => wants::files(&subject.repo, subject.number),
            // In pages, unlike the page of a commit, which needs only the first.
            Self::Some { first, last, .. } if first == last => {
                Want::rest(format!("{}?per_page=100", code::commit(&subject.repo, last).key()))
            }
            Self::Some { base, last, .. } => code::compare(&subject.repo, &format!("{base}...{last}")),
        }
    }

    /// The commit whose files these are.
    pub fn end<'a>(&'a self, head: &'a str) -> &'a str {
        match self {
            Self::All => head,
            Self::Some { last, .. } => last,
        }
    }

    /// Lines that can take comments, given GitHub's diff here and that of the whole pull request.
    pub fn limits(&self, head: &str, here: &render::diff::FileDiff, whole: Option<&Limits>) -> Limits {
        match self {
            Self::All => here.limits(),
            // The old side is another commit than the one the pull request starts from.
            Self::Some { last, .. } if last == head => {
                Limits { old: vec![], new: whole.map(|w| w.new.clone()).unwrap_or_default() }
            }
            Self::Some { .. } => here.added_limits(),
        }
    }

    /// The side and the line where a thread stands in these commits.
    pub fn place(&self, head: &str, thread: &LineThread) -> Option<(bool, u32)> {
        let current = thread.line.filter(|_| !thread.outdated);
        match self {
            Self::All => current.map(|line| (thread.old_side, line)),
            Self::Some { last, .. } if thread.old_side || thread.first_commit != *last && last != head => None,
            Self::Some { last, .. } if last == head => current.map(|line| (false, line)),
            Self::Some { .. } => thread.first_line.map(|line| (false, line)),
        }
    }

    /// `commits` are those of the pull request, the oldest first. With `more`, everything between what is
    /// picked now and the new one.
    pub fn pick(&self, commits: &[CommitItem], at: usize, more: bool) -> Self {
        let picked = self.picked(commits).filter(|_| more);
        let (from, to) = picked.map_or((at, at), |p| (p.start.min(at), at.max(p.end - 1)));
        let (Some(first), Some(last)) = (commits.get(from), commits.get(to)) else { return Self::All };
        let base = first.parents.first().map(|p| p.sha.clone()).unwrap_or_default();
        Self::Some { base, first: first.sha.clone(), last: last.sha.clone(), unseen: false }
    }

    /// What was pushed after the review of `seen`. `None` when there is nothing new.
    pub fn since(commits: &[CommitItem], seen: &str) -> Option<Self> {
        let last = commits.last()?.sha.clone();
        if last == seen {
            return None;
        }
        let first = commits.iter().position(|c| c.sha == seen).map(|at| commits[at + 1].sha.clone());
        Some(Self::Some { base: seen.into(), first: first.unwrap_or_default(), last, unseen: true })
    }

    pub fn picked(&self, commits: &[CommitItem]) -> Option<std::ops::Range<usize>> {
        let Self::Some { first, last, .. } = self else { return None };
        let at = |sha: &str| commits.iter().position(|c| c.sha == sha);
        Some(at(first)?..at(last)? + 1)
    }

    fn label(&self, commits: &[CommitItem]) -> String {
        match self {
            Self::All => "All commits".into(),
            Self::Some { unseen: true, .. } => "New since my review".into(),
            Self::Some { last, .. } => match self.picked(commits).map(|p| p.len()) {
                Some(count) if count > 1 => format!("{count} commits"),
                _ => format!("Commit {}", short(last)),
            },
        }
    }
}

impl ThreadPage {
    /// The commit that a comment on the shown lines is about.
    pub(in crate::thread) fn shown_commit(&self) -> String {
        let head = self.shown_head();
        self.files.as_ref().map_or(head, |s| s.span.end(head)).to_string()
    }

    /// Whether what shows ends with the newest commit that was loaded. Only then can a comment wait for a review.
    pub(super) fn is_at_head(&self) -> bool {
        self.shown_commit() == self.shown_head()
    }

    pub(super) fn show_span(&mut self, span: Span, cx: &mut Context<Self>) {
        let Some(state) = self.files.as_mut().filter(|s| s.span != span) else { return };
        state.span = span;
        state.loaded = false;
        // Loading anew anyway, so with what was pushed.
        (state.news, state.refreshing) = (false, true);
        if let Some(pull) = &self.model.pull {
            state.ends = Some((pull.head.sha.clone(), pull.base.name.clone()));
        }
        state.list.scroll_to(ListOffset::default());
        let want = state.span.want(&self.subject);
        // One commit never changes, and a range between two commits doesn't either.
        let max_age = if state.span == Span::All { crate::thread::FRESH } else { 24 * 3600 };
        self.want(want, max_age, cx);
        self.load_files(cx);
        cx.notify();
    }

    pub(super) fn commits_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = self.files.as_ref().expect("drawing files");
        let (span, commits) = (state.span.clone(), state.commits.clone());
        let unseen = self.model.reviewed.as_deref().and_then(|seen| Span::since(&commits, seen));
        // Lines being written about would lose their place.
        let busy = self.is_on_lines();
        let view = cx.entity().downgrade();
        Button::new("commits-menu")
            .small()
            .label(span.label(&commits))
            .dropdown_caret(true)
            .disabled(busy)
            .dropdown_menu(move |mut menu, _, _| {
                let item = |label: SharedString, checked: bool, to: Span| {
                    let view = view.clone();
                    PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.show_span(to.clone(), cx));
                    })
                };
                menu = menu.scrollable(true).max_h(px(420.)).max_w(px(420.));
                menu = menu.item(item("All commits".into(), span == Span::All, Span::All));
                menu = match &unseen {
                    Some(to) => menu.item(item("New since my review".into(), span == *to, to.clone())),
                    None => menu.item(PopupMenuItem::new("New since my review").disabled(true)),
                };
                if commits.len() > 1 {
                    menu = menu.separator().label("Shift-click picks several");
                }
                let picked = span.picked(&commits).unwrap_or_default();
                for (at, commit) in commits.iter().enumerate() {
                    let (view, commits) = (view.clone(), commits.clone());
                    let label = format!("{} {}", short(&commit.sha), commit.title());
                    menu = menu.item(PopupMenuItem::new(label).checked(picked.contains(&at)).on_click(
                        move |event, _, cx| {
                            let more = event.modifiers().shift;
                            let _ = view.update(cx, |this, cx| {
                                let Some(state) = &this.files else { return };
                                this.show_span(state.span.pick(&commits, at, more), cx);
                            });
                        },
                    ));
                }
                menu
            })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn commits() -> Vec<CommitItem> {
        let parent = |sha: &str| serde_json::json!({ "sha": sha });
        let commit = |sha: &str, before: &str| serde_json::json!({ "sha": sha, "parents": [parent(before)] });
        serde_json::from_value(serde_json::json!([commit("a", "base"), commit("b", "a"), commit("c", "b")])).unwrap()
    }

    fn some(base: &str, first: &str, last: &str, unseen: bool) -> Span {
        Span::Some { base: base.into(), first: first.into(), last: last.into(), unseen }
    }

    #[test]
    fn picking_one_commit_and_several() {
        let commits = commits();
        let one = Span::All.pick(&commits, 1, false);
        assert_eq!(one, some("a", "b", "b", false));
        assert_eq!(one.pick(&commits, 2, true), some("a", "b", "c", false));
        assert_eq!(one.pick(&commits, 0, true), some("base", "a", "b", false));
        assert_eq!(one.pick(&commits, 0, false), some("base", "a", "a", false));
        // Nothing was picked before, so there is nothing to add to.
        assert_eq!(Span::All.pick(&commits, 2, true), some("b", "c", "c", false));
        assert_eq!(one.label(&commits), "Commit b");
        assert_eq!(some("base", "a", "c", false).label(&commits), "3 commits");
    }

    #[test]
    fn what_is_new_since_a_review() {
        let commits = commits();
        assert_eq!(Span::since(&commits, "a"), Some(some("a", "b", "c", true)));
        assert_eq!(Span::since(&commits, "c"), None);
        // The commit went away with a force push.
        assert_eq!(Span::since(&commits, "x"), Some(some("x", "", "c", true)));
        assert_eq!(Span::since(&[], "x"), None);
    }
}
