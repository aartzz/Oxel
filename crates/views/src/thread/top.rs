//! The top of the page: title, state, branches and tabs. It scrolls away with the page,
//! and a slim bar takes its place.

use github::models::BranchRef;
use gpui_kit::{prelude::*, *};
use store::ItemState;
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, Octicon, Palette, PopupMenuItem, color,
    octicon, time,
};

use super::{Tab, ThreadPage, model::Outcome, side::PickerKind};
use crate::{
    Route,
    bits::{code_title, counter, hstack, leads_to, line_counts, line_squares, login, page_column, vstack},
    cards::{self, Subject},
    hub,
};

/// Height of the bar that stays.
pub(super) const SLIM: Pixels = px(58.);
/// Height of the whole top with a title of one line, until it was measured.
pub(super) const USUAL: Pixels = px(152.);

fn state_name(state: ItemState) -> &'static str {
    match state {
        ItemState::Open => "Open",
        ItemState::Draft => "Draft",
        ItemState::Merged => "Merged",
        ItemState::Closed | ItemState::NotPlanned => "Closed",
        ItemState::Unknown => "",
    }
}

fn state_background(state: ItemState, is_pull: bool, p: &Palette) -> u32 {
    match state {
        ItemState::Open => p.bg_open_emphasis,
        ItemState::Merged => p.bg_done_emphasis,
        ItemState::Closed if is_pull => p.bg_closed_emphasis,
        ItemState::Closed => p.bg_done_emphasis,
        _ => p.bg_draft_emphasis,
    }
}

/// A branch as github.com names it: with its owner only if it's in another repository.
fn branch_name(head: &BranchRef, repo: &str) -> String {
    let here = head.repo.as_ref().is_some_and(|r| r.full_name.eq_ignore_ascii_case(repo));
    match &head.label {
        Some(label) if !here => label.clone(),
        _ => head.name.clone(),
    }
}

impl ThreadPage {
    /// The room at the start of each tab's content that the top covers, besides the slim bar.
    pub(super) fn room(&self) -> Pixels {
        (self.top - SLIM).max(px(0.))
    }

    /// How far the top is scrolled away.
    fn away(&self) -> Pixels {
        let room = self.room();
        let in_list = |list: &ListState| match list.logical_scroll_top() {
            ListOffset { item_ix: 0, offset_in_item } => offset_in_item,
            _ => room,
        };
        let scrolled = match self.tab {
            Tab::Conversation => in_list(&self.list),
            Tab::Files => self.files_list().map_or(px(0.), in_list),
            Tab::Commits | Tab::Checks => -self.scroll.offset().y,
        };
        scrolled.clamp(px(0.), room)
    }

    /// What the top still covers of a tab's content.
    pub(super) fn covered(&self) -> Pixels {
        self.room() - self.away()
    }

    /// For the wheel over the bar, where no content is.
    fn scroll_content(&self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let by = event.delta.pixel_delta(window.line_height()).y;
        match self.tab {
            Tab::Conversation => self.list.scroll_by(-by),
            Tab::Files => {
                if let Some(list) = self.files_list() {
                    list.scroll_by(-by);
                }
            }
            Tab::Commits | Tab::Checks => {
                let at = self.scroll.offset();
                let y = (at.y + by).clamp(-self.scroll.max_offset().y, px(0.));
                self.scroll.set_offset(point(at.x, y));
            }
        }
        cx.notify();
    }

    fn back_to_top(&self, cx: &mut Context<Self>) {
        let start = ListOffset { item_ix: 0, offset_in_item: px(0.) };
        match self.tab {
            Tab::Conversation => self.list.scroll_to(start),
            Tab::Files => {
                if let Some(list) = self.files_list() {
                    list.scroll_to(start);
                }
            }
            Tab::Commits | Tab::Checks => self.scroll.set_offset(point(px(0.), px(0.))),
        }
        cx.notify();
    }

    fn pill(&self, cx: &App) -> Option<Div> {
        let p = cx.palette();
        let (state, is_pull) = (self.model.state(), self.subject.is_pull);
        let (icon, _) = super::state_icon(is_pull, state, p);
        (state != ItemState::Unknown).then(|| {
            hstack(4.)
                .flex_none()
                .h(px(32.))
                .px(px(12.))
                .rounded_full()
                .bg(color(state_background(state, is_pull, p)))
                .text_color(color(p.fg_on_emphasis))
                .font_weight(FontWeight::MEDIUM)
                .child(octicon(icon, p.fg_on_emphasis))
                .child(state_name(state))
        })
    }

    /// The red mark of an issue that waits for another one.
    fn blocked_pill(&self, cx: &App) -> Option<Div> {
        let p = cx.palette();
        self.is_blocked().then(|| {
            hstack(4.)
                .flex_none()
                .h(px(32.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(color(p.fg_danger))
                .text_color(color(p.fg_danger))
                .font_weight(FontWeight::MEDIUM)
                .child(octicon(Octicon::Blocked, p.fg_danger))
                .child("Blocked")
        })
    }

    /// A branch, which leads to its files.
    fn branch(&self, id: &'static str, name: String, branch: &BranchRef, cx: &App) -> AnyElement {
        let p = cx.palette();
        let order = if id == "base-branch" { 2 } else { 3 };
        let shown = div()
            .id(id)
            .min_w_0()
            .px(px(6.))
            .rounded(px(6.))
            .bg(color(p.bg_accent_muted))
            .text_color(color(p.fg_link))
            .font_family(cx.look().code_font.clone())
            .text_size(px(12.))
            .line_height(px(20.));
        // A deleted fork has no files to show.
        let Some(repo) = &branch.repo else {
            return shown.child(ui::RichText::plain((id, 1usize), order, name)).into_any_element();
        };
        let route = Route::Code { repo: repo.full_name.clone(), rev: branch.name.clone(), path: String::new() };
        let url: SharedString = route.url().into();
        let range = 0..name.len();
        let account = self.subject.account;
        let open_route = route.clone();
        let text = ui::RichText::plain((id, 1usize), order, name.clone()).with_links(
            std::rc::Rc::from([(range, url)]),
            std::rc::Rc::new(move |_, background, _, cx| {
                let r = open_route.clone();
                hub(cx).clone().update(cx, |h, cx| h.open(account, r, background, cx));
            }),
        );
        crate::bits::link_menu(shown.role(Role::Link).aria_label(name), account, route)
            .hover(|s| s.underline())
            .child(text)
            .into_any_element()
    }

    /// Who wants what: the line under the title.
    fn story(&self, slim: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let account = self.subject.account;
        let author = self.model.author().map(|a| a.login.clone()).unwrap_or_default();
        let line = hstack(5.).flex_1().min_w_0().overflow_hidden().text_color(color(p.fg_muted));
        let Some(pull) = &self.model.pull else {
            // A pull request's own answer may come after what it shares with issues.
            let Some(issue) = self.model.issue.as_ref().filter(|i| !i.is_pull_request()) else { return line };
            let comments =
                if issue.comments == 1 { "1 comment".into() } else { format!("{} comments", issue.comments) };
            return line
                .child(login(account, &author))
                .child("opened this")
                .child(time::timestamp(&issue.created_at, time::now()))
                .child(format!("· {comments}"));
        };
        let commits = if pull.commits == 1 { "1 commit".into() } else { format!("{} commits", pull.commits) };
        let (who, verb) = match &pull.merged_by {
            Some(by) if pull.is_merged() => (by.login.clone(), "merged"),
            _ if pull.is_merged() => (author, "merged"),
            _ => (author, "wants to merge"),
        };
        let base = if !slim && pull.is_open() && self.can_change(cx) {
            let button = hstack(4.)
                .id("change-base-branch")
                .role(Role::Button)
                .aria_label(format!("Change base branch {}", pull.base.name))
                .px(px(6.))
                .rounded(px(6.))
                .bg(color(p.bg_accent_muted))
                .text_color(color(p.fg_link))
                .font_family(cx.look().code_font.clone())
                .text_size(px(12.))
                .line_height(px(20.))
                .cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .on_click(cx.listener(|this, _, window, cx| this.open_picker(PickerKind::BaseBranch, window, cx)))
                .child(pull.base.name.clone())
                .child(octicon(Octicon::TriangleDown, p.fg_link).size(px(12.)));
            let picker = self
                .base_picker()
                .map(|picker| deferred(div().absolute().top(px(28.)).left_0().child(picker)).with_priority(2));
            div().relative().flex_none().child(button).children(picker).into_any_element()
        } else {
            self.branch("base", pull.base.name.clone(), &pull.base, cx)
        };
        let name = pull.head.name.clone();
        let copy = ui::copy_branch_button("copy-branch", name);
        let merged = pull.merged_at.as_deref().filter(|_| pull.is_merged());
        let small = window.viewport_size().width < px(768.);
        line.child(login(account, &who))
            .child(div().flex_none().child(format!("{verb} {commits} into")))
            .child(base)
            .child("from")
            .child(self.branch("head", branch_name(&pull.head, &self.subject.repo), &pull.head, cx))
            .child(copy)
            .children(merged.filter(|_| !small).map(|at| div().flex_none().child(time::timestamp(at, time::now()))))
    }

    fn title_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if let Some(input) = &self.new_title {
            return hstack(8.)
                .child(div().flex_1().child(Input::new(input)))
                .child(
                    Button::new("save-title")
                        .primary()
                        .label("Save")
                        .on_click(cx.listener(|this, _, window, cx| this.finish_title(true, window, cx))),
                )
                .child(
                    Button::new("cancel-title")
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| this.finish_title(false, window, cx))),
                );
        }
        let is_pull = self.subject.is_pull;
        let (size, line) = if window.viewport_size().width < px(768.) { (24., 32.) } else { (32., 40.) };
        let (needle, current) = self.title_find_mark();
        let title =
            div().flex_1().min_w_0().text_size(px(size)).line_height(px(line)).font_weight(FontWeight::SEMIBOLD).child(
                crate::bits::code_title_rich(
                    "thread-title-text",
                    1,
                    self.model.title(),
                    Some(self.subject.number),
                    needle,
                    current,
                    cx,
                ),
            );
        let buttons = hstack(8.)
            .flex_none()
            .h(px(line))
            .when(self.can_change(cx), |d| {
                d.child(
                    Button::new("edit-title")
                        .small()
                        .label("Edit")
                        .tooltip("Edit title")
                        .on_click(cx.listener(|this, _, window, cx| this.start_title(window, cx))),
                )
            })
            .when(self.model.pull.is_some(), |d| {
                d.child(
                    Button::new("pr-checkout")
                        .small()
                        .icon(Octicon::GitBranch)
                        .label("Check out")
                        .tooltip(format!(
                            "Check out pull request locally ({})",
                            crate::shortcut_rules::format_chord("shift-o")
                        ))
                        .loading(self.checking_out)
                        .disabled(self.checking_out)
                        .on_click(cx.listener(|this, _, window, cx| this.checkout_pull(window, cx))),
                )
            })
            .when(is_pull, |d| {
                let (account, repo, number) = (self.subject.account, self.subject.repo.clone(), self.subject.number);
                let new = Button::new("pr-codespace").small().icon(Octicon::Codespaces).tooltip("New codespace");
                let new = new.accessibility_label("New codespace");
                d.child(new.on_click(move |_, window, cx| {
                    crate::new_codespace(account, repo.clone(), Some(number), String::new(), window, cx);
                }))
            })
            .when(!is_pull, |d| {
                let (account, repo) = (self.subject.account, self.subject.repo.clone());
                d.child(Button::new("new-issue").primary().small().label("New issue").on_click(move |e, _, cx| {
                    let route = Route::NewIssue(repo.clone());
                    hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().secondary(cx), cx));
                }))
            })
            .children(self.issue_menu(cx))
            .children(self.pull_menu(cx));
        div().flex().gap(px(16.)).child(title).child(buttons)
    }

    fn pull_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.subject.is_pull {
            return None;
        }
        let items: Vec<_> =
            self.offers(cx).into_iter().filter(|offer| matches!(offer.id, "archive-pull" | "unarchive-pull")).collect();
        let stack_on = self.stack_on_target();
        if items.is_empty() && stack_on.is_none() {
            return None;
        }
        let view = cx.weak_entity();
        let button = Button::new("pull-menu").small().icon(Octicon::KebabHorizontal).accessibility_label("More");
        Some(
            button
                .dropdown_menu(move |mut menu, _, _| {
                    if let Some((parent, stack)) = stack_on {
                        let view = view.clone();
                        menu =
                            menu.item(PopupMenuItem::new(format!("Stack on #{parent}")).on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| this.stack_on(parent, stack, cx));
                            }));
                    }
                    for offer in &items {
                        let (view, what) = (view.clone(), offer.what.clone());
                        menu = menu.item(PopupMenuItem::new(offer.name).on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| this.take(what.clone(), window, cx));
                        }));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    fn parent(&self, cx: &App) -> Option<AnyElement> {
        let p = cx.palette();
        let parent = self.model.parent_issue.as_ref().filter(|_| !self.subject.is_pull)?;
        let repo = parent.repo_full_name().unwrap_or(&self.subject.repo).to_string();
        let number = parent.number;
        let state = if parent.is_open() { ItemState::Open } else { ItemState::Closed };
        let (glyph, tint) = super::state_icon(false, state, p);
        let link = hstack(6.)
            .id("parent-issue-link")
            .aria_label(format!("Parent issue #{number} {}", parent.title))
            .text_size(px(12.))
            .text_color(color(p.fg_muted));
        let link = leads_to(link, self.subject.account, Route::Issue { repo: repo.clone(), number })
            .hover(|s| s.text_color(color(p.fg_link)))
            .child(octicon(glyph, tint).size(px(14.)))
            .child(div().truncate().child(code_title(&parent.title, cx)))
            .child(div().flex_none().child(format!("#{number}")));
        Some(cards::pointed(link, self.subject.account, Subject::Thread { repo, number }).into_any_element())
    }

    /// Why checking out didn't work.
    fn checkout_failed(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = cx.palette();
        let error = self.checkout_error.clone()?;
        let close = Button::new("pr-checkout-err-close")
            .xsmall()
            .ghost()
            .icon(Octicon::X)
            .accessibility_label("Dismiss error")
            .on_click(cx.listener(|this, _, _, cx| {
                this.checkout_error = None;
                cx.notify();
            }));
        let notice = hstack(8.)
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(color(p.bg_danger_muted))
            .border_1()
            .border_color(color(p.border_danger_muted))
            .child(octicon(Octicon::Alert, p.fg_danger))
            .child(div().flex_1().text_size(px(12.)).text_color(color(p.fg_danger)).child(error))
            .child(close);
        Some(notice)
    }

    fn tabs(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let width = window.viewport_size().width;
        let pull = self.model.pull.as_ref();
        let failing = self.model.checks.iter().any(|c| c.outcome == Outcome::Failed);
        let tab = |id: &'static str, tab: Tab, icon: Octicon, name: &'static str, count: Option<u64>| {
            let active = self.tab == tab;
            hstack(8.)
                .id(id)
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(active)
                .flex_none()
                .h(px(40.))
                .px(px(16.))
                .border_l_1()
                .border_t_1()
                .border_r_1()
                .rounded_t(px(6.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| this.set_tab(tab, window, cx)))
                .map(|d| match active {
                    // Its background hides the line below the tabs.
                    true => d.bg(color(p.bg_default)).border_color(color(p.border_default)),
                    false => d
                        .border_color(transparent_black())
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default))),
                })
                .child(octicon(icon, if active { p.fg_default } else { p.fg_muted }))
                .child(name)
                .children(count.map(|n| counter(n, p).text_color(color(p.fg_default))))
        };
        let comments = pull.map(|p| p.comments + p.review_comments);
        let checks = Some(self.model.checks.len() as u64).filter(|n| *n > 0);
        let check_icon = if failing { Octicon::X } else { Octicon::Checklist };
        let line = div().absolute().bottom_0().left_0().right_0().h(px(1.)).bg(color(p.border_default));
        hstack(0.)
            .id("tabs")
            .role(Role::TabList)
            .relative()
            .child(line)
            .child(tab("conversation", Tab::Conversation, Octicon::CommentDiscussion, "Conversation", comments))
            .child(tab("commits", Tab::Commits, Octicon::GitCommit, "Commits", pull.map(|p| p.commits)))
            .child(tab("checks", Tab::Checks, check_icon, "Checks", checks))
            .child(tab("files", Tab::Files, Octicon::FileDiff, "Files changed", pull.map(|p| p.changed_files)))
            .child(div().flex_1())
            .children(pull.filter(|_| width >= px(640.)).map(|pull| {
                let squares = (width >= px(768.)).then(|| line_squares(pull.additions, pull.deletions, p));
                hstack(8.).flex_none().child(line_counts(pull.additions, pull.deletions, p)).children(squares)
            }))
    }

    /// The changed files use the whole window, and the top goes along.
    fn column(&self, window: &Window) -> Div {
        page_column(window).when(self.tab == Tab::Files, |d| d.max_w_full())
    }

    fn review_strip(&self, cx: &App) -> Option<Div> {
        let subject = &self.subject;
        if !subject.is_pull {
            return None;
        }
        let account = subject.account;
        let left = hub(cx).read(cx).reviews_left(account, &subject.repo, subject.number)?;
        let current = (subject.repo.clone(), subject.number);
        let text = if left == 0 {
            "This is the last one waiting for your review".to_owned()
        } else {
            format!("{left} more waiting for your review")
        };
        let button = Button::new("next-review").small().label(if left == 0 { "Done" } else { "Next review" }).on_click(
            move |_, _, cx| {
                hub(cx).clone().update(cx, |hub, cx| {
                    if left == 0 {
                        hub.finish_reviews(account, cx);
                    } else {
                        hub.next_review(account, Some(current.clone()), cx);
                    }
                });
            },
        );
        let p = cx.palette();
        Some(
            hstack(8.)
                .px(px(12.))
                .py(px(6.))
                .bg(color(p.bg_muted))
                .border_1()
                .border_color(color(p.border_muted))
                .rounded(px(6.))
                .text_size(px(12.))
                .child(octicon(Octicon::Eye, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(text))
                .child(button),
        )
    }

    pub(super) fn whole_top(
        &self,
        notices: Vec<Div>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = cx.palette();
        let is_pull = self.subject.is_pull;
        let story = hstack(8.)
            .min_h(px(32.))
            .children(self.pill(cx))
            .children(self.blocked_pill(cx))
            .child(self.story(false, window, cx));
        let line = div().mt(px(8.)).h(px(1.)).bg(color(p.border_default));
        let content = vstack(8.)
            .pt(px(24.))
            .children(self.review_strip(cx))
            .children(self.parent(cx))
            .child(self.title_row(window, cx))
            .child(story)
            .children(self.checkout_failed(cx))
            .children(self.leaving(cx))
            .map(|d| if is_pull { d.child(self.tabs(window, cx).mt(px(8.))) } else { d.child(line) });
        let top = div().w_full().bg(color(p.bg_default)).child(self.column(window).child(content)).children(notices);
        let view = cx.entity();
        div()
            .absolute()
            .top(-self.away())
            .left_0()
            .right_0()
            .on_children_prepainted(move |bounds, _, cx| {
                let Some(height) = bounds.first().map(|b| b.size.height) else { return };
                if view.read(cx).top == height {
                    return;
                }
                // Everything below it is being drawn right now, and moves in the next frame.
                let view = view.clone();
                cx.defer(move |cx| {
                    view.update(cx, |this, cx| {
                        this.top = height;
                        this.list.remeasure_items(0..this.list.item_count().min(1));
                        if let Some(list) = this.files_list() {
                            list.remeasure_items(0..list.item_count().min(1));
                        }
                        cx.notify();
                    });
                });
            })
            .child(top)
    }

    /// The bar that stays, and what makes the wheel work over it.
    pub(super) fn slim_top(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let bar = (self.away() >= self.room() && self.room() > px(0.)).then(|| {
            let title = div()
                .id("to-top")
                .role(Role::Button)
                .aria_label("Back to the top")
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .hover(|s| s.text_color(color(p.fg_link)))
                .on_click(cx.listener(|this, _, _, cx| this.back_to_top(cx)))
                .child(code_title(self.model.title(), cx));
            let title = hstack(6.)
                .child(title)
                .child(div().flex_none().text_color(color(p.fg_muted)).child(format!("#{}", self.subject.number)));
            let words = vstack(0.)
                .flex_1()
                .min_w_0()
                .line_height(px(20.))
                .child(title)
                .child(self.story(true, window, cx).text_size(px(12.)));
            let row = hstack(12.).h_full().children(self.pill(cx)).child(words);
            div()
                .size_full()
                .bg(color(p.bg_default))
                .border_b_1()
                .border_color(color(p.border_default))
                .child(self.column(window).h_full().child(row))
        });
        div()
            .id("slim")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(SLIM)
            .on_scroll(cx.listener(|this, event, window, cx| this.scroll_content(event, window, cx)))
            .children(bar)
    }

    /// Where a menu of the sidebar opens.
    pub(super) fn picker_top(&self) -> Pixels {
        SLIM + self.covered() + px(8.)
    }
}

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    use github::models::Repository;

    use super::*;

    #[test]
    fn a_branch_shows_its_owner_only_if_it_is_elsewhere() {
        let head = |repo: Option<&str>| BranchRef {
            label: Some("ada:fix".into()),
            name: "fix".into(),
            repo: repo.map(|r| Repository { full_name: r.into(), ..Default::default() }),
            ..Default::default()
        };
        assert_eq!(branch_name(&head(Some("Acme/rocket")), "acme/rocket"), "fix");
        assert_eq!(branch_name(&head(Some("ada/rocket")), "acme/rocket"), "ada:fix");
        assert_eq!(branch_name(&head(None), "acme/rocket"), "ada:fix");
    }
}

#[cfg(test)]
mod review_tests {
    use core::prelude::v1::test;
    use std::sync::Arc;

    use gpui_kit::*;
    use serde_json::json;

    use super::{Tab, ThreadPage, hub};
    use crate::review_queue;

    #[gpui_kit::test]
    fn strip_only_during_the_round(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        let me = serde_json::from_value(json!({"id": 1, "login": "mona-dev", "avatar_url": ""})).unwrap();
        store.save_account(&me).unwrap();
        let page = json!({"total_count": 2, "items": [
            {"number": 41, "repository_url": "https://api.github.com/repos/acme/rocket"},
            {"number": 42, "repository_url": "https://api.github.com/repos/acme/rocket"}
        ]});
        store.save_page(1, &review_queue::want().key(), &page.to_string(), None, None).unwrap();
        crate::code::testing::start(store, dir.path(), cx);
        let window = cx
            .add_window(|window, cx| ThreadPage::new(1, "Acme/Rocket".into(), 42, Some(Tab::Conversation), window, cx));
        window
            .update(cx, |page, _, cx| {
                assert!(page.review_strip(cx).is_none());
                let hub = hub(cx).clone();
                hub.update(cx, |hub, cx| hub.next_review(1, None, cx));
                assert_eq!(hub.read(cx).reviews_left(1, "Acme/Rocket", 41), Some(1));
                assert!(page.review_strip(cx).is_none());
                hub.update(cx, |hub, cx| hub.next_review(1, Some(("ACME/Rocket".into(), 41)), cx));
                assert_eq!(hub.read(cx).reviews_left(1, "Acme/Rocket", 42), Some(0));
                assert!(page.review_strip(cx).is_some());
                hub.update(cx, |hub, cx| hub.next_review(1, None, cx));
                assert_eq!(hub.read(cx).reviews_left(1, "Acme/Rocket", 41), Some(1));
                assert!(page.review_strip(cx).is_none());
                hub.update(cx, |hub, cx| hub.finish_reviews(1, cx));
                assert!(page.review_strip(cx).is_none());
            })
            .unwrap();
    }
}
