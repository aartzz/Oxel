//! What can be done with this issue or pull request right now. The buttons and the palette both
//! ask here, so that they agree on when something is possible and send the same.

use gpui_kit::{base::TextSelection, *};
use store::ItemState;
use sync::{Action, Edit};
use ui::{Button, Notification, Octicon, WindowExt};

use super::{Row, Tab, ThreadPage, fate::Ask, links::Relation, model::Subject, side::PickerKind};
use crate::{
    PageAction, hub,
    page::{Question, action},
};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Offer {
    /// Also the button's, where one has it.
    pub id: &'static str,
    pub name: &'static str,
    pub icon: Octicon,
    pub what: What,
}

/// The edits are made when the offer is, so that doing one twice can't turn it into its opposite.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum What {
    Act(Edit),
    /// Closes or reopens, and sends the comment that was written.
    State(Edit),
    Pick(PickerKind),
    /// Opens the form that asks first.
    Merge {
        bypass: bool,
    },
    Revert,
    Rebase(Edit),
    Archive {
        pull: String,
        archived: bool,
    },
    Fate(Ask),
    Subscribe(bool),
    Review,
    Comment,
    Title,
    Checkout,
}

/// Why a conversation is locked: the button's id, its place in the menu, in the palette, and GitHub's word.
const LOCKS: [(&str, &str, &str, Option<&str>); 5] = [
    ("lock", "Lock without reason", "Lock conversation", None),
    ("lock-off-topic", "Off-topic", "Lock conversation as off-topic", Some("off-topic")),
    ("lock-heated", "Too heated", "Lock conversation as too heated", Some("too heated")),
    ("lock-resolved", "Resolved", "Lock conversation as resolved", Some("resolved")),
    ("lock-spam", "Spam", "Lock conversation as spam", Some("spam")),
];

pub(super) fn lock_label(id: &str) -> Option<&'static str> {
    LOCKS.iter().find(|lock| lock.0 == id).map(|lock| lock.1)
}

impl ThreadPage {
    pub(super) fn offers(&self, cx: &App) -> Vec<Offer> {
        if self.left.is_some() || self.rows.is_empty() {
            return vec![];
        }
        let mut all = vec![];
        let mut add = |id, name, icon, what| all.push(Offer { id, name, icon, what });
        let is_pull = self.subject.is_pull;
        let editable = self.can_edit_meta(cx);

        if !self.is_archived() {
            add("write-comment", "Write a comment", Octicon::Comment, What::Comment);
        }
        if is_pull {
            add("review", "Review changes…", Octicon::Eye, What::Review);
            self.offer_merging(&mut add);
        }
        self.offer_closing(&mut add, cx);
        if editable {
            if is_pull {
                add("reviewers", "Choose reviewers…", Octicon::People, What::Pick(PickerKind::Reviewers));
            }
            add("assignees", "Assign…", Octicon::Person, What::Pick(PickerKind::Assignees));
            add("labels", "Label…", Octicon::Tag, What::Pick(PickerKind::Labels));
            if self.has_types() {
                add("type", "Choose the type…", Octicon::IssueOpened, What::Pick(PickerKind::Type));
            }
            add("milestone", "Choose the milestone…", Octicon::Milestone, What::Pick(PickerKind::Milestone));
        }
        if self.can_change(cx) {
            if self.new_title.is_none() {
                add("edit-title", "Edit title", Octicon::Pencil, What::Title);
            }
            if is_pull {
                add("base", "Change the base branch…", Octicon::GitBranch, What::Pick(PickerKind::BaseBranch));
            }
        }
        if self.model.pull.is_some() && !self.checking_out {
            add("pr-checkout", "Check out", Octicon::GitBranch, What::Checkout);
        }
        match self.subscribed_state() {
            true => add("toggle-subscribe", "Unsubscribe", Octicon::BellSlash, What::Subscribe(false)),
            false => add("toggle-subscribe", "Subscribe", Octicon::Bell, What::Subscribe(true)),
        }
        if editable && self.model.locked() {
            let edit = Edit::Lock { locked: false, reason: None };
            add("unlock-conversation", "Unlock conversation", Octicon::Unlock, What::Act(edit));
        } else if editable {
            for (id, _, name, reason) in LOCKS {
                let edit = Edit::Lock { locked: true, reason: reason.map(str::to_string) };
                add(id, name, Octicon::Lock, What::Act(edit));
            }
        }
        if !is_pull && self.can_push() {
            match self.model.issue.as_ref().is_some_and(|i| i.pinned) {
                true => add("pin-issue", "Unpin issue", Octicon::PinSlash, What::Act(Edit::Pin { pinned: false })),
                false => add("pin-issue", "Pin issue", Octicon::Pin, What::Act(Edit::Pin { pinned: true })),
            }
        }
        if is_pull
            && self.can_triage()
            && let Some(extra) = &self.model.extra.pull_request
            && !extra.id.is_empty()
        {
            if extra.is_archived {
                add(
                    "unarchive-pull",
                    "Unarchive pull request…",
                    Octicon::Archive,
                    What::Archive { pull: extra.id.clone(), archived: false },
                );
            } else {
                add(
                    "archive-pull",
                    "Archive pull request…",
                    Octicon::Archive,
                    What::Archive { pull: extra.id.clone(), archived: true },
                );
            }
        }
        let known = self.model.issue.as_ref().is_some_and(|issue| !issue.node_id.is_empty());
        if !is_pull && known && self.model.leaving.is_none() {
            if self.can_write() {
                add("transfer", "Transfer issue…", Octicon::ArrowRight, What::Fate(Ask::Transfer));
            }
            if self.model.links.as_ref().is_some_and(|links| links.viewer_can_delete) {
                add("delete", "Delete issue…", Octicon::Trash, What::Fate(Ask::Delete));
            }
        }
        all
    }

    fn offer_closing(&self, add: &mut impl FnMut(&'static str, &'static str, Octicon, What), cx: &App) {
        let state = self.model.state();
        let is_pull = self.subject.is_pull;
        let may_close = self.model.links.as_ref().is_some_and(|links| links.viewer_can_close);
        if !(may_close || self.can_change(cx)) || state == ItemState::Merged {
            return;
        }
        let open = matches!(state, ItemState::Open | ItemState::Draft);
        let empty = self.composer.read(cx).value(cx).trim().is_empty();
        let name = match (open, is_pull, empty) {
            (false, _, true) => "Reopen",
            (false, _, false) => "Reopen with comment",
            (_, _, false) => "Close with comment",
            (_, true, _) => "Close pull request",
            (_, false, _) => "Close issue",
        };
        let icon = match (open, is_pull) {
            (true, true) => Octicon::GitPullRequestClosed,
            (true, false) => Octicon::IssueClosed,
            (false, true) => Octicon::GitPullRequest,
            (false, false) => Octicon::IssueReopened,
        };
        let reason = (open && !is_pull).then(|| "completed".to_string());
        add("close", name, icon, What::State(Edit::State { open: !open, reason }));
        if open && !is_pull {
            let edit = Edit::State { open: false, reason: Some("not_planned".into()) };
            // Both send what is in the comment field too, and say so.
            let (not_planned, duplicate) = match empty {
                true => ("Close as not planned", "Close as duplicate…"),
                false => ("Comment and close as not planned", "Comment and close as duplicate…"),
            };
            add("not-planned", not_planned, Octicon::Skip, What::State(edit));
            let tie = PickerKind::Tie(Relation::CloseAsDuplicate);
            add("duplicate", duplicate, Octicon::Duplicate, What::Pick(tie));
        }
    }

    /// What the merge box offers, and the way back to a draft.
    fn offer_merging(&self, add: &mut impl FnMut(&'static str, &'static str, Octicon, What)) {
        let state = self.model.state();
        if matches!(state, ItemState::Merged | ItemState::Closed) {
            if state == ItemState::Merged && self.can_revert() {
                add("revert", "Revert", Octicon::History, What::Revert);
            }
            return self.offer_branch(add);
        }
        let extra = self.model.extra.pull_request.clone().unwrap_or_default();
        let sha = self.model.sha().to_string();
        let can_write = self.can_write();
        let draft = state == ItemState::Draft;
        let merge_state = extra.merge_state_status.as_str();
        if merge_state == "BEHIND" && (self.can_push() || extra.viewer_can_update) && !sha.is_empty() {
            let edit = Edit::UpdateBranch { expected_head: sha.clone() };
            add("update-branch", "Update branch", Octicon::Sync, What::Act(edit));
            let pull_id = self.revert_pull_id();
            if !pull_id.is_empty() && !self.rebase_sent_for(&sha) {
                let rebase = Edit::RebaseBranch { pull: pull_id, expected_head: sha.clone() };
                add("rebase-branch", "Update with rebase…", Octicon::Sync, What::Rebase(rebase));
            }
        }
        let mine = can_write || extra.viewer_did_author;
        let async_busy =
            self.model.merge_track.as_ref().is_some_and(|t| t.status == sync::stacks::MergeTrackStatus::Pending);
        if self.model.merging || async_busy {
            return;
        }
        let pull = extra.id.clone();
        if draft {
            if mine {
                let edit = Edit::Draft { pull, draft: false };
                add("ready", "Ready for review", Octicon::GitPullRequest, What::Act(edit));
            }
            return;
        }
        let open = self.model.pull.as_ref().is_some_and(|p| p.is_open() && !p.draft);
        if open && mine && !extra.is_in_merge_queue && self.model.extra.pull_request.is_some() {
            let edit = Edit::Draft { pull: pull.clone(), draft: true };
            add("to-draft", "Convert to draft", Octicon::GitPullRequestDraft, What::Act(edit));
        }
        if !can_write || self.methods().is_empty() {
            return;
        }
        let queue = |queued| {
            What::Act(Edit::Queue {
                branch: self.model.pull.as_ref().map(|p| p.base.name.clone()).unwrap_or_default(),
                jump: false,
                pull: pull.clone(),
                queued,
                sha: sha.clone(),
            })
        };
        if extra.is_in_merge_queue {
            return add("leave-queue", "Remove from queue", Octicon::GitMergeQueue, queue(false));
        }
        let ready = matches!(merge_state, "CLEAN" | "UNSTABLE" | "HAS_HOOKS");
        let stack_blocked = self.stack_merge_plan().is_some_and(|plan| plan.blocked_below.is_some());
        if ready && !stack_blocked && extra.is_merge_queue_enabled {
            add("merge", "Add to merge queue", Octicon::GitMergeQueue, queue(true));
        } else if ready && !stack_blocked {
            let name = match self.method() {
                "MERGE" => "Merge pull request",
                other => super::merge::method_name(other),
            };
            add("merge", name, Octicon::GitMerge, What::Merge { bypass: false });
        }
        let auto = |method| What::Act(Edit::AutoMerge { pull: pull.clone(), method });
        if extra.auto_merge_request.is_some() {
            if extra.viewer_can_disable_auto_merge {
                add("no-auto-merge", "Turn off auto-merge", Octicon::X, auto(None));
            }
        } else if !ready && extra.viewer_can_enable_auto_merge {
            let method = Some(self.method().to_string());
            add("auto-merge", "Merge when ready", Octicon::GitMerge, auto(method));
        }
        if !ready && extra.viewer_can_merge_as_admin && extra.mergeable == "MERGEABLE" {
            add("merge-anyway", "Merge without waiting…", Octicon::Alert, What::Merge { bypass: true });
        }
    }

    /// Deletes or brings back the branch of a finished pull request, if it is in this repository.
    fn offer_branch(&self, add: &mut impl FnMut(&'static str, &'static str, Octicon, What)) {
        let Some(pull) = self.model.pull.as_ref().filter(|_| self.can_push()) else { return };
        let same_repo = pull.head.repo.as_ref().is_some_and(|r| r.full_name.eq_ignore_ascii_case(&self.subject.repo));
        let (name, sha) = (pull.head.name.clone(), pull.head.sha.clone());
        let Some(branches) = self.model.branches.as_ref().filter(|_| same_repo && !name.is_empty() && !sha.is_empty())
        else {
            return;
        };
        let default_branch = self.model.templates.as_ref().and_then(|t| t.default_branch_ref.as_ref());
        if default_branch.is_some_and(|branch| branch.name == name) {
            return;
        }
        match branches.iter().find(|b| b.name == name) {
            Some(branch) if branch.protected => {}
            Some(_) => {
                let edit = Edit::DeleteBranch { name, sha };
                add("delete-branch", "Delete branch", Octicon::Trash, What::Act(edit));
            }
            None => {
                let edit = Edit::RestoreBranch { name, sha };
                add("restore-branch", "Restore branch", Octicon::GitBranch, What::Act(edit));
            }
        }
    }

    /// Whether issues here have types.
    pub(super) fn has_types(&self) -> bool {
        !self.subject.is_pull
            && (!self.model.issue_types.is_empty() || self.model.issue.as_ref().is_some_and(|i| i.kind.is_some()))
    }

    pub(super) fn take(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            What::Act(edit) => self.act(edit, cx),
            What::State(edit) => self.comment(Some(edit), window, cx),
            What::Pick(kind) => self.open_picker(kind, window, cx),
            What::Fate(ask) => self.ask_fate(ask, window, cx),
            What::Merge { bypass } => {
                self.set_tab(Tab::Conversation, window, cx);
                // What was typed into the form stays.
                if self.merge_form.as_ref().is_none_or(|form| form.bypass != bypass) {
                    self.open_merge_form(bypass, window, cx);
                }
            }
            What::Revert => {
                self.set_tab(Tab::Conversation, window, cx);
                if self.revert_form.is_none() {
                    self.open_revert_form(window, cx);
                }
            }
            What::Rebase(edit) => self.confirm_rebase(edit, window, cx),
            What::Archive { pull, archived } => self.confirm_archive(pull, archived, window, cx),
            What::Subscribe(subscribed) => {
                let Subject { account, repo, number, .. } = self.subject.clone();
                let action = Action::edit(repo, number, Edit::Subscribe { subscribed });
                if let Ok(id) = hub(cx).read(cx).engine.create(account, action) {
                    self.subscribed = Some((id as i64, subscribed));
                }
                cx.notify();
            }
            What::Review => {
                self.set_tab(Tab::Files, window, cx);
                self.open_review(window, cx);
            }
            What::Comment => {
                let selected = super::tools::quoted(&TextSelection::selected_text(window, cx));
                self.quote(&selected, window, cx);
            }
            What::Title => {
                self.start_title(window, cx);
            }
            What::Checkout => self.checkout_pull(window, cx),
        }
    }

    /// Does what the palette listed a while ago, unless that has changed since. Asks first where that matters.
    fn take_listed(&mut self, offer: &Offer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(question) = self.question(offer).filter(|_| self.offers(cx).contains(offer)) else {
            return self.take_if_offered(offer, window, cx);
        };
        let (view, offer) = (cx.weak_entity(), offer.clone());
        question.ask(offer.name, window, cx, move |window, cx| {
            let _ = view.update(cx, |this, cx| this.take_if_offered(&offer, window, cx));
        });
    }

    fn take_if_offered(&mut self, offer: &Offer, window: &mut Window, cx: &mut Context<Self>) {
        if !self.offers(cx).contains(offer) {
            let text = format!("“{}” isn't possible anymore, because this page has changed.", offer.name);
            return window.push_notification(Notification::warning(text), cx);
        }
        self.take(offer.what.clone(), window, cx);
        if matches!(offer.what, What::Merge { .. } | What::Revert)
            && let Some(item_ix) = self.rows.iter().position(|row| *row == Row::Merge)
        {
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
        }
    }

    fn question(&self, offer: &Offer) -> Option<Question> {
        let What::Act(edit) = &offer.what else { return None };
        let number = self.subject.number;
        let base = self.model.pull.as_ref().map(|pull| pull.base.name.as_str()).unwrap_or_default();
        let (title, about, danger) = match edit {
            Edit::Queue { queued: true, .. } => (
                format!("Add pull request #{number} to the merge queue?"),
                format!("GitHub merges it into {base} when it's its turn."),
                false,
            ),
            Edit::AutoMerge { method: Some(_), .. } => (
                format!("Merge pull request #{number} when it's ready?"),
                format!("GitHub merges it into {base} by itself once everything passes."),
                false,
            ),
            Edit::DeleteBranch { name, .. } => (
                format!("Delete the branch {name}?"),
                format!("It disappears from {} for everyone.", self.subject.repo),
                true,
            ),
            _ => return None,
        };
        Some(Question { title, about, danger })
    }

    pub(super) fn queue_route(&self) -> Option<crate::Route> {
        let extra = self.model.extra.pull_request.as_ref()?;
        let branch = self.model.pull.as_ref()?.base.name.clone();
        ((extra.is_merge_queue_enabled || extra.is_in_merge_queue) && !branch.is_empty())
            .then(|| crate::Route::MergeQueue { repo: self.subject.repo.clone(), branch })
    }
    pub(super) fn page_actions(&self, cx: &mut Context<Self>) -> Vec<PageAction> {
        let keys = |id| match id {
            "write-comment" => Some("r"),
            "reviewers" => Some("q"),
            "assignees" => Some("a"),
            "labels" => Some("l"),
            "milestone" => Some("m"),
            "pr-checkout" => Some("shift-o"),
            _ => None,
        };
        let all = self.offers(cx).into_iter();
        let mut actions: Vec<_> = all
            .map(|offer| {
                let (id, name, icon) = (offer.id, offer.name, offer.icon);
                let name = if self.question(&offer).is_some() { format!("{name}…") } else { name.into() };
                action(id, name, icon, cx, move |this, window, cx| this.take_listed(&offer, window, cx)).keys(keys(id))
            })
            .collect();
        if let Some(route) = self.queue_route() {
            actions.push(action("merge-queue", "Open merge queue", Octicon::GitMergeQueue, cx, move |this, _, cx| {
                hub(cx).clone().update(cx, |hub, cx| hub.open(this.subject.account, route.clone(), false, cx))
            }));
        }
        actions
    }
}

impl Offer {
    pub fn button(self, cx: &mut Context<ThreadPage>) -> Button {
        let what = self.what;
        Button::new(self.id)
            .label(self.name)
            .on_click(cx.listener(move |this, _, window, cx| this.take(what.clone(), window, cx)))
    }
}
