//! What an issue is tied to: the sidebar's "Relationships" and "Development", and finding what to tie it to.

use std::{collections::HashMap, time::Duration};

use github::{
    graph::{LinkedIssue, LinkedIssues, LinkedPull, RepoName},
    models::{Issue, SearchPage},
};
use gpui_kit::{prelude::*, *};
use store::ItemState;
use sync::{Edit, Want, issue_links::LinkChange, wants};
use ui::{ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, Palette, PopupMenuItem, Tooltip, color, octicon};

use super::{ThreadPage, parse_issue_ref, side::PickerKind, state_icon};
use crate::{
    Route,
    bits::{code_title, hstack, icon_button, leads_to, vstack},
    cards::{self, Subject},
    hub, open_link,
    picker::{PickerFooter, PickerItem, PickerVisual},
};

/// How long to wait for more typing before GitHub is asked.
const PAUSE: Duration = Duration::from_millis(350);

/// How another issue, or a pull request, stands to this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Relation {
    Parent,
    BlockedBy,
    Blocking,
    Related,
    Duplicate,
    /// The same, from the button that sends the comment too.
    CloseAsDuplicate,
    /// A pull request that closes this.
    Pull,
}

impl Relation {
    const MENU: [(Self, &'static str); 5] = [
        (Self::Parent, "Set parent…"),
        (Self::BlockedBy, "Mark as blocked by…"),
        (Self::Blocking, "Mark as blocking…"),
        (Self::Related, "Add related issues…"),
        (Self::Duplicate, "Mark as duplicate of…"),
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Parent => "Parent issue",
            Self::BlockedBy => "Blocked by",
            Self::Blocking => "Blocking",
            Self::Related => "Related issues",
            Self::Duplicate => "Duplicate of",
            Self::CloseAsDuplicate => "Close as duplicate of",
            Self::Pull => "Pull requests that close this",
        }
    }

    pub(super) fn multi(self) -> bool {
        !matches!(self, Self::Parent | Self::Duplicate | Self::CloseAsDuplicate)
    }
}

/// Finding issues for a picker.
#[derive(Default)]
pub(super) struct Finder {
    /// What the picker's items answer.
    typed: String,
    /// Everything that was offered, by its id. What was ticked may not be among the answers any more.
    known: HashMap<String, Found>,
    waiting: Option<Task<()>>,
}

#[derive(Debug, Clone, PartialEq)]
struct Found {
    issue: LinkedIssue,
    is_pull: bool,
    draft: bool,
}

impl Found {
    fn new(issue: &Issue, here: &str) -> Self {
        let merged = issue.pull_request.as_ref().is_some_and(|pull| pull.merged_at.is_some());
        let state = if merged { "MERGED".into() } else { issue.state.to_uppercase() };
        let linked = LinkedIssue {
            id: issue.node_id.clone(),
            number: issue.number,
            title: issue.title.clone(),
            state,
            state_reason: issue.state_reason.as_ref().map(|reason| reason.to_uppercase()),
            repository: RepoName {
                name_with_owner: issue.repo_full_name().unwrap_or(here).into(),
                ..Default::default()
            },
        };
        Self { issue: linked, is_pull: issue.is_pull_request(), draft: issue.draft }
    }

    fn pull(pull: &LinkedPull) -> Self {
        let issue = LinkedIssue {
            id: pull.id.clone(),
            number: pull.number,
            title: pull.title.clone(),
            state: pull.state.clone(),
            state_reason: None,
            repository: pull.repository.clone(),
        };
        Self { issue, is_pull: true, draft: pull.is_draft }
    }

    fn as_pull(&self) -> LinkedPull {
        LinkedPull {
            id: self.issue.id.clone(),
            number: self.issue.number,
            title: self.issue.title.clone(),
            state: self.issue.state.clone(),
            is_draft: self.draft,
            repository: self.issue.repository.clone(),
        }
    }

    fn state(&self) -> ItemState {
        match (self.issue.state.as_str(), self.issue.state_reason.as_deref()) {
            ("MERGED", _) => ItemState::Merged,
            ("OPEN", _) if self.draft => ItemState::Draft,
            ("OPEN", _) => ItemState::Open,
            (_, Some("NOT_PLANNED" | "DUPLICATE")) => ItemState::NotPlanned,
            _ => ItemState::Closed,
        }
    }

    fn route(&self) -> Route {
        let (repo, number) = (self.issue.repository.name_with_owner.clone(), self.issue.number);
        match self.is_pull {
            true => Route::Pull { repo, number, tab: super::Tab::Conversation },
            false => Route::Issue { repo, number },
        }
    }

    fn item(&self, p: &Palette) -> PickerItem {
        let (icon, _) = state_icon(self.is_pull, self.state(), p);
        PickerItem {
            id: self.issue.id.clone(),
            title: self.issue.title.clone(),
            detail: Some(format!("{}#{}", self.issue.repository.name_with_owner, self.issue.number)),
            visual: PickerVisual::Icon(icon),
        }
    }
}

/// What to ask GitHub's search for the words. The issue's own repository comes first.
fn searches(typed: &str, repo: &str, pulls: bool) -> Vec<String> {
    let kind = if pulls { "is:pr" } else { "is:issue" };
    let owner = repo.split_once('/').map_or(repo, |(owner, _)| owner);
    let places = |token: &str| ["repo:", "org:", "user:"].iter().any(|place| token.to_lowercase().starts_with(place));
    match typed {
        "" => vec![format!("repo:{repo} {kind}")],
        _ if typed.split_whitespace().any(places) => vec![format!("{kind} {typed}")],
        _ => vec![format!("repo:{repo} {kind} {typed}"), format!("user:{owner} {kind} {typed}")],
    }
}

/// Whether what was typed can only be one issue. A bare number may also be a word of a title.
fn names_one(typed: &str) -> bool {
    typed.contains('#') || typed.contains("://")
}

impl ThreadPage {
    fn tied(&self, relation: Relation) -> Vec<Found> {
        let Some(links) = &self.model.links else { return vec![] };
        let one = |issue: &LinkedIssue| Found { issue: issue.clone(), is_pull: false, draft: false };
        let all = |list: &LinkedIssues| list.iter().map(one).collect();
        match relation {
            Relation::Parent => links.parent.iter().map(one).collect(),
            Relation::BlockedBy => all(&links.blocked_by),
            Relation::Blocking => all(&links.blocking),
            Relation::Related => all(&links.relates_to),
            Relation::Duplicate | Relation::CloseAsDuplicate => links.duplicate_of.iter().map(one).collect(),
            Relation::Pull => {
                links.closed_by_pull_requests_references.iter().flat_map(|l| l.iter()).map(Found::pull).collect()
            }
        }
    }

    /// Whether an issue that blocks this one is still open.
    pub(super) fn is_blocked(&self) -> bool {
        let open = self.model.state() == ItemState::Open;
        open && self
            .model
            .links
            .as_ref()
            .is_some_and(|links| links.blocked_by.iter().any(|issue| issue.state == "OPEN"))
    }

    fn lookups(&self, relation: Relation) -> (Option<(String, u64)>, Vec<Want>) {
        let (typed, repo) = (self.finder.typed.as_str(), &self.subject.repo);
        let one = parse_issue_ref(typed, repo);
        let words = match one {
            Some(_) if names_one(typed) => vec![],
            _ => searches(typed, repo, relation == Relation::Pull),
        };
        (one, words.iter().map(|words| wants::search(words, "updated", 1)).collect())
    }

    /// Starts looking for what a picker offers.
    pub(super) fn start_finding(&mut self, relation: Relation, cx: &mut Context<Self>) -> Vec<String> {
        self.finder = Finder::default();
        let tied = self.tied(relation);
        let ids = tied.iter().map(|found| found.issue.id.clone()).collect();
        self.finder.known.extend(tied.into_iter().map(|found| (found.issue.id.clone(), found)));
        self.look_up(relation, cx);
        ids
    }

    pub(super) fn typed_in_picker(&mut self, typed: String, cx: &mut Context<Self>) {
        self.finder.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                let Some(PickerKind::Tie(relation)) = this.picker.as_ref().map(|active| active.kind) else { return };
                this.finder.typed = typed;
                this.look_up(relation, cx);
                this.refresh_picker(cx);
            });
        }));
    }

    pub(super) fn finder_typed(&self) -> String {
        self.finder.typed.clone()
    }

    fn look_up(&mut self, relation: Relation, cx: &mut Context<Self>) {
        let (one, searches) = self.lookups(relation);
        for want in searches {
            self.want(want, 60, cx);
        }
        if let Some((repo, number)) = one {
            self.want(wants::issue(&repo, number), 60, cx);
        }
    }

    /// Remembers what is offered, so that a choice still means something after more typing.
    pub(super) fn note_found(&mut self, relation: Relation, cx: &App) {
        let (found, _) = self.found(relation, cx);
        self.finder.known.extend(found.into_iter().map(|found| (found.issue.id.clone(), found)));
    }

    fn found(&self, relation: Relation, cx: &App) -> (Vec<Found>, bool) {
        let hub = hub(cx).read(cx);
        let (account, here) = (self.subject.account, &self.subject.repo);
        let (one, searches) = self.lookups(relation);
        let mut found = if self.finder.typed.is_empty() { self.tied(relation) } else { vec![] };
        let mut loading = false;
        if let Some((repo, number)) = one {
            let key = wants::issue(&repo, number).key();
            let issue: Option<Issue> = hub.store.page_as(account, &key).ok().flatten();
            loading |= issue.is_none() && hub.engine.page_state(account, &key).loading;
            found.extend(issue.map(|issue| Found::new(&issue, &repo)));
        }
        for want in searches {
            let page: Option<SearchPage<Issue>> = hub.store.page_as(account, &want.key()).ok().flatten();
            loading |= page.is_none() && hub.engine.page_state(account, &want.key()).loading;
            found.extend(page.into_iter().flat_map(|page| page.items).map(|issue| Found::new(&issue, here)));
        }
        let pulls = relation == Relation::Pull;
        let mut seen = std::collections::HashSet::new();
        found.retain(|other| {
            let issue = &other.issue;
            let this =
                issue.number == self.subject.number && issue.repository.name_with_owner.eq_ignore_ascii_case(here);
            !this && other.is_pull == pulls && !issue.id.is_empty() && seen.insert(issue.id.clone())
        });
        (found, loading)
    }

    pub(super) fn found_items(&self, relation: Relation, cx: &App) -> (Vec<PickerItem>, bool) {
        let (found, loading) = self.found(relation, cx);
        (found.iter().map(|found| found.item(cx.palette())).collect(), loading)
    }

    pub(super) fn tie_footer(&self, relation: Relation) -> Option<PickerFooter> {
        let label = match relation {
            Relation::Parent => "Remove parent",
            Relation::Duplicate => "Not a duplicate",
            _ => return None,
        };
        (!self.tied(relation).is_empty()).then(|| PickerFooter { label: label.into(), icon: Some(Octicon::X) })
    }

    pub(super) fn untie(&mut self, relation: Relation, cx: &mut Context<Self>) {
        for found in self.tied(relation) {
            self.tie(relation, found, false, cx);
        }
    }

    pub(super) fn apply_ties(
        &mut self,
        relation: Relation,
        initial: &[String],
        chosen: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = |ids: &[String], but: &[String]| -> Vec<Found> {
            let new = ids.iter().filter(|id| !but.contains(id));
            new.filter_map(|id| self.finder.known.get(id).cloned()).collect()
        };
        let (gone, new) = (known(initial, chosen), known(chosen, initial));
        if relation == Relation::CloseAsDuplicate {
            if let Some(other) = new.into_iter().next() {
                self.comment(Some(Edit::Link(LinkChange::Duplicate { other: other.issue, on: true })), window, cx);
            }
            return;
        }
        // Another parent or original takes the place of the one before.
        for found in gone.into_iter().filter(|_| relation.multi()) {
            self.tie(relation, found, false, cx);
        }
        for found in new {
            self.tie(relation, found, true, cx);
        }
    }

    fn tie(&mut self, relation: Relation, found: Found, on: bool, cx: &mut Context<Self>) {
        let change = match relation {
            Relation::Parent => {
                let Some(id) = self.model.issue.as_ref().map(|issue| issue.id).filter(|id| *id != 0) else { return };
                LinkChange::Parent { id, parent: found.issue, on }
            }
            Relation::BlockedBy => LinkChange::BlockedBy { other: found.issue, on },
            Relation::Blocking => LinkChange::Blocking { other: found.issue, on },
            Relation::Related => LinkChange::Related { other: found.issue, on },
            Relation::Duplicate | Relation::CloseAsDuplicate => LinkChange::Duplicate { other: found.issue, on },
            Relation::Pull => LinkChange::Pull { other: found.as_pull(), on },
        };
        self.act(Edit::Link(change), cx);
    }

    // Drawing

    fn tie_heading(&self, title: &'static str, cx: &App) -> Div {
        let p = cx.palette();
        hstack(4.).w_full().child(
            div()
                .flex_1()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.fg_muted))
                .child(title),
        )
    }

    fn tied_row(&self, group: &'static str, index: usize, found: &Found, cx: &App) -> Stateful<Div> {
        let p = cx.palette();
        let (icon, tint) = state_icon(found.is_pull, found.state(), p);
        let LinkedIssue { title, number, repository, .. } = &found.issue;
        let place = match repository.name_with_owner.eq_ignore_ascii_case(&self.subject.repo) {
            true => format!("#{number}"),
            false => format!("{}#{number}", repository.name_with_owner),
        };
        let row = hstack(8.)
            .id(SharedString::from(format!("{group}-{index}")))
            .aria_label(format!("{title} {place}"))
            .items_start()
            .hover(|s| s.text_color(color(p.fg_link)));
        leads_to(row, self.subject.account, found.route()).child(octicon(icon, tint).mt(px(2.))).child(
            vstack(0.)
                .flex_1()
                .min_w_0()
                .child(cards::pointed(
                    div().truncate().child(code_title(title, cx)),
                    self.subject.account,
                    Subject::Thread { repo: repository.name_with_owner.clone(), number: *number },
                ))
                .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(place)),
        )
    }

    pub(super) fn relationships(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let links = self.model.links.as_ref()?;
        let p = cx.palette();
        let muted = |text: SharedString| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let group = |relation: Relation, hidden: u64| {
            let tied = self.tied(relation);
            (!tied.is_empty() || hidden > 0).then(|| {
                let open = relation == Relation::BlockedBy && self.is_blocked();
                vstack(6.)
                    .child(
                        hstack(4.)
                            .when(open, |d| d.child(octicon(Octicon::Blocked, p.fg_danger).size(px(12.))))
                            .child(muted(relation.title().into())),
                    )
                    .children(tied.iter().enumerate().map(|(i, found)| self.tied_row(relation.title(), i, found, cx)))
                    .when(hidden > 0, |d| {
                        let count = if hidden == 1 { "1 issue".into() } else { format!("{hidden} issues") };
                        d.child(muted(format!("{count} you can't see").into()))
                    })
            })
        };
        let groups: Vec<_> = [
            group(Relation::Parent, 0),
            group(Relation::BlockedBy, links.blocked_by.hidden()),
            group(Relation::Blocking, links.blocking.hidden()),
            group(Relation::Related, links.relates_to.hidden()),
            group(Relation::Duplicate, 0),
        ]
        .into_iter()
        .flatten()
        .collect();
        let empty = groups.is_empty();
        let view = cx.weak_entity();
        let gear = self.can_edit_meta(cx).then(|| {
            Button::new("gear-Relationships")
                .ghost()
                .small()
                .icon(Octicon::Gear)
                .accessibility_label("Relationships")
                .dropdown_menu(move |mut menu, _, _| {
                    for (relation, label) in Relation::MENU {
                        let view = view.clone();
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| this.open_picker(PickerKind::Tie(relation), window, cx));
                        }));
                    }
                    menu
                })
        });
        Some(
            section(p)
                .child(self.tie_heading("Relationships", cx).children(gear))
                .children(groups)
                .when(empty, |d| d.child(muted("None yet".into())))
                .into_any_element(),
        )
    }

    /// Branches and pull requests of an issue.
    pub(super) fn issue_development(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let links = self.model.links.as_ref()?;
        let p = cx.palette();
        let account = self.subject.account;
        let can_push = self.can_push();
        let branches = links.linked_branches.iter().filter_map(|branch| Some((branch, branch.r#ref.as_ref()?)));
        let branches = branches.enumerate().map(|(i, (branch, at))| {
            let repo = &at.repository.name_with_owner;
            let url = format!("https://github.com/{repo}/tree/{}", at.name);
            let name = match repo.eq_ignore_ascii_case(&self.subject.repo) {
                true => at.name.clone(),
                false => format!("{repo}:{}", at.name),
            };
            let id = branch.id.clone();
            hstack(8.)
                .child(octicon(Octicon::GitBranch, p.fg_muted))
                .child(
                    div()
                        .id(("linked-branch", i))
                        .role(Role::Link)
                        .aria_label(name.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .hover(|s| s.text_color(color(p.fg_link)))
                        .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                        .child(name),
                )
                // GitHub hasn't named a new one yet.
                .when(can_push && !id.is_empty(), |d| {
                    d.child(
                        icon_button(("unlink-branch", i), Octicon::X, "Unlink branch", p)
                            .size(px(20.))
                            .tooltip(|window, cx| Tooltip::new("Unlink branch. The branch stays.").build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(Edit::Link(LinkChange::UnlinkBranch { id: id.clone() }), cx);
                            })),
                    )
                })
        });
        let branches: Vec<_> = branches.collect();
        let pulls = self.tied(Relation::Pull);
        let empty = branches.is_empty() && pulls.is_empty();
        let gear = can_push.then(|| {
            icon_button("gear-Development", Octicon::Gear, "Link pull requests", p).size(px(24.)).on_click(
                cx.listener(|this, _, window, cx| this.open_picker(PickerKind::Tie(Relation::Pull), window, cx)),
            )
        });
        let create = can_push.then(|| {
            hstack(0.).child(
                Button::new("create-branch")
                    .link()
                    .small()
                    .px_0()
                    .label("Create a branch")
                    .on_click(cx.listener(|this, _, window, cx| this.ask_branch(window, cx))),
            )
        });
        Some(
            section(p)
                .child(self.tie_heading("Development", cx).children(gear))
                .children(branches)
                .children(pulls.iter().enumerate().map(|(i, pull)| self.tied_row("Pull", i, pull, cx)))
                .when(empty, |d| {
                    d.child(
                        div().text_size(px(12.)).text_color(color(p.fg_muted)).child("No branches or pull requests"),
                    )
                })
                .children(create)
                .into_any_element(),
        )
    }
}

fn section(p: &Palette) -> Div {
    vstack(8.).py(px(16.)).border_b_1().border_color(color(p.border_muted))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn words_are_looked_for_here_first_and_then_with_the_owner() {
        assert_eq!(searches("", "o/r", false), ["repo:o/r is:issue"]);
        assert_eq!(searches("fuel leak", "o/r", false), ["repo:o/r is:issue fuel leak", "user:o is:issue fuel leak"]);
        assert_eq!(searches("repo:a/b leak", "o/r", true), ["is:pr repo:a/b leak"]);
    }

    #[test]
    fn a_link_names_one_issue_and_a_number_may_be_a_word() {
        assert!(names_one("a/b#4") && names_one("#4") && names_one("https://github.com/a/b/issues/4"));
        assert!(!names_one("404") && !names_one("leak"));
    }
}
