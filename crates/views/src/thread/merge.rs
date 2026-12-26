//! The box that says whether a pull request can be merged, and merges it.

use gpui_kit::{prelude::*, *};
use store::ItemState;
use sync::{Action, Edit, Remark, Suggestion, agents};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputState, Octicon, PopupMenuItem, Switch,
    Textarea, TextareaState, WindowExt, badge, color, octicon,
};

use super::{MergeForm, ThreadPage, checks::summary, model::Outcome, offers::Offer};
use crate::{
    bits::{hstack, vstack},
    branch_rules::{self, Why},
};

pub(super) fn method_name(method: &str) -> &'static str {
    match method {
        "SQUASH" => "Squash and merge",
        "REBASE" => "Rebase and merge",
        _ => "Create a merge commit",
    }
}

fn minutes(seconds: u64) -> String {
    match seconds.div_ceil(60) {
        0 | 1 => "a minute".into(),
        n @ ..90 => format!("{n} minutes"),
        n => format!("{} hours", (n + 30) / 60),
    }
}

fn preference_key(account: u64, repo: &str) -> String {
    format!("merge_method:{account}:{}", repo.to_ascii_lowercase())
}

pub(super) fn preferred(account: u64, repo: &str, cx: &App) -> Option<String> {
    use settings::MergeMethod::*;
    let hub = crate::hub(cx).read(cx);
    match hub.settings.merge.method {
        Last => hub.store.setting(&preference_key(account, repo)).ok().flatten(),
        Merge => Some("MERGE".into()),
        Rebase => Some("REBASE".into()),
        Squash => Some("SQUASH".into()),
    }
}

impl ThreadPage {
    pub(super) fn methods(&self) -> Vec<&'static str> {
        let extra = &self.model.extra;
        [
            (extra.merge_commit_allowed, "MERGE"),
            (extra.squash_merge_allowed, "SQUASH"),
            (extra.rebase_merge_allowed, "REBASE"),
        ]
        .into_iter()
        .filter_map(|(allowed, name)| allowed.then_some(name))
        .collect()
    }

    /// The way to merge that the user picked, or used last on GitHub.
    pub(super) fn method(&self) -> &str {
        let methods = self.methods();
        let wanted = self.merge_method.as_deref().or(self.model.extra.viewer_default_merge_method.as_deref());
        methods.iter().find(|m| Some(**m) == wanted).or(methods.first()).copied().unwrap_or("MERGE")
    }

    pub(super) fn open_merge_form(&mut self, bypass: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pull) = &self.model.pull else { return };
        let method = self.method().to_string();
        let head = pull.head.label.as_deref().unwrap_or(&pull.head.name).replace(':', "/");
        let (title, message) = match method.as_str() {
            "MERGE" => (format!("Merge pull request #{} from {head}", pull.number), pull.title.clone()),
            _ => (format!("{} (#{})", pull.title, pull.number), String::new()),
        };
        let (suggested_title, suggested_message) =
            self.model.extra.pull_request.as_ref().filter(|extra| extra.head_ref_oid == self.model.sha()).map_or(
                (None, None),
                |extra| match method.as_str() {
                    "MERGE" => (extra.merge_title.as_ref(), extra.merge_body.as_ref()),
                    "SQUASH" => (extra.squash_title.as_ref(), extra.squash_body.as_ref()),
                    _ => (None, None),
                },
            );
        let title = suggested_title.filter(|s| !s.trim().is_empty()).cloned().unwrap_or(title);
        let message = suggested_message.cloned().unwrap_or(message);
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        title.update(cx, |title, cx| title.focus(window, cx));
        self.merge_form = Some(MergeForm {
            method,
            title,
            message: cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10).default_value(message)),
            bypass,
        });
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn merge(&mut self, cx: &mut Context<Self>) {
        if self.stack_merge_plan().is_some_and(|plan| plan.blocked_below.is_some()) {
            return;
        }
        let (Some(form), sha) = (self.merge_form.take(), self.model.sha().to_string()) else { return };
        let account = self.subject.account;
        let _ = crate::hub(cx).read(cx).store.set_account_setting(
            account,
            &preference_key(account, &self.subject.repo),
            &form.method,
        );
        let method = form.method.to_lowercase();
        let title = form.title.read(cx).value().to_string();
        let message = form.message.read(cx).value().to_string();
        let edit = match self.stack_merge_plan() {
            Some(plan) => Edit::MergeAsync {
                method,
                action: "default".into(),
                title,
                message,
                sha,
                below: plan.below,
                bypass: form.bypass,
            },
            None => Edit::Merge { method, title, message, sha, bypass: form.bypass },
        };
        self.act(edit, cx);
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn is_archived(&self) -> bool {
        self.subject.is_pull && self.model.extra.pull_request.as_ref().is_some_and(|e| e.is_archived)
    }

    pub(super) fn rebase_sent_for(&self, sha: &str) -> bool {
        if self.model.rebasing_head.as_deref() == Some(sha) {
            return true;
        }
        self.rebased_head
            .as_ref()
            .is_some_and(|(id, head)| head == sha && !self.model.refused.iter().any(|entry| entry.id == *id))
    }

    pub(super) fn confirm_rebase(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, edit) = (view.clone(), edit.clone());
            dialog
                .title("Update branch with rebase?")
                .description("This rewrites the commits of the branch onto the base branch.")
                .show_cancel(true)
                .ok_text("Update with rebase")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let expected_head = match &edit {
                            Edit::RebaseBranch { expected_head, .. } => Some(expected_head.clone()),
                            _ => None,
                        };
                        let action = Action::edit(&this.subject.repo, this.subject.number, edit.clone());
                        if let Ok(id) = crate::hub(cx).read(cx).engine.create(this.subject.account, action)
                            && let Some(head) = expected_head
                        {
                            this.rebased_head = Some((id as i64, head));
                        }
                        cx.notify();
                    });
                    true
                })
        });
    }

    pub(super) fn confirm_archive(
        &mut self,
        pull: String,
        archived: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let state = self.model.state();
        let (title, description, ok_text) = if archived {
            let desc = if matches!(state, ItemState::Open | ItemState::Draft) {
                "It's closed, hidden from everyone without triage access, and nobody can comment or react."
            } else {
                "It's hidden from everyone without triage access, and nobody can comment or react."
            };
            ("Archive this pull request?", desc, "Archive")
        } else {
            let desc = if state == ItemState::Merged {
                "Everyone who can see the repository can see it again, and comment."
            } else {
                "Everyone who can see the repository can see it again, and comment. It stays closed."
            };
            ("Unarchive this pull request?", desc, "Unarchive")
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, pull) = (view.clone(), pull.clone());
            dialog.title(title).description(description).show_cancel(true).ok_text(ok_text).on_ok(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.act(Edit::Archive { pull: pull.clone(), archived }, cx);
                });
                true
            })
        });
    }

    fn update_branch_control(&self, offers: &[Offer], cx: &mut Context<Self>) -> Option<AnyElement> {
        let update = offers.iter().find(|offer| offer.id == "update-branch").cloned()?;
        let rebase = offers.iter().find(|offer| offer.id == "rebase-branch").cloned();
        let merge_what = update.what.clone();
        let view = cx.weak_entity();
        let menu = Button::new("update-branch-method")
            .dropdown_caret(true)
            .tooltip("Choose how to update the branch")
            .accessibility_label("Choose how to update the branch")
            .dropdown_menu(move |mut menu, _, _| {
                let (view_m, merge_what) = (view.clone(), merge_what.clone());
                menu = menu.item(PopupMenuItem::new("Update with merge commit").on_click(move |_, window, cx| {
                    let _ = view_m.update(cx, |this, cx| this.take(merge_what.clone(), window, cx));
                }));
                if let Some(rebase) = &rebase {
                    let (view_r, rebase_what) = (view.clone(), rebase.what.clone());
                    menu = menu.item(PopupMenuItem::new("Update with rebase").on_click(move |_, window, cx| {
                        let _ = view_r.update(cx, |this, cx| this.take(rebase_what.clone(), window, cx));
                    }));
                }
                menu
            });
        Some(hstack(4.).child(update.button(cx)).child(menu).into_any_element())
    }

    pub(super) fn confirm_delete(&mut self, on: Remark, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this comment?")
                .description("It disappears from GitHub for everyone. This can't be undone.")
                .show_cancel(true)
                .ok_text("Delete")
                .ok_variant(ui::ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.act(Edit::DeleteComment { on }, cx));
                    true
                })
        });
    }

    pub(super) fn confirm_suggestion(&mut self, change: Suggestion, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, change) = (view.clone(), change.clone());
            let lines = match (change.from, change.to) {
                (from, to) if from == to => format!("line {from}"),
                (from, to) => format!("lines {from} to {to}"),
            };
            let title = change.message.lines().next().unwrap_or_default();
            dialog
                .title("Commit this suggestion?")
                .description(format!(
                    "This changes {lines} of {} on the branch {} of {}. The commit is called “{title}”.",
                    change.path, change.branch, change.repo
                ))
                .show_cancel(true)
                .ok_text("Commit")
                .on_ok(move |_, _, cx| {
                    let edit = Edit::Suggest(change.clone().into());
                    let _ = view.update(cx, |this, cx| this.act(edit, cx));
                    true
                })
        });
    }

    pub(super) fn merge_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let state = self.model.state();
        let extra = self.model.extra.pull_request.clone().unwrap_or_default();
        let finished = |icon, tint: u32, background: u32, title: &'static str, text: String| {
            let words = vstack(2.)
                .flex_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(color(p.fg_muted)).child(text));
            hstack(12.)
                .p(px(16.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(background))
                .bg(color(p.bg_default))
                .child(badge(icon, tint, background))
                .child(words)
        };
        let white = p.fg_on_emphasis;
        let offers = self.offers(cx);
        let button = |id: &str| offers.iter().find(|offer| offer.id == id).cloned();
        if state == ItemState::Merged || state == ItemState::Closed {
            let (icon, bg, title, text) = if state == ItemState::Merged {
                (Octicon::GitMerge, p.bg_done_emphasis, "Merged", "The changes are in the base branch.".to_string())
            } else {
                (
                    Octicon::GitPullRequestClosed,
                    p.bg_closed_emphasis,
                    "Closed",
                    "The changes were not merged.".to_string(),
                )
            };
            let revert = if state == ItemState::Merged && self.model.reverting {
                Some(Button::new("revert").disabled(true).loading(true).label("Reverting…"))
            } else {
                button("revert").map(|offer| offer.button(cx))
            };
            let branch = button("delete-branch").or(button("restore-branch")).map(|offer| offer.button(cx));
            let head = finished(icon, white, bg, title, text).children(revert).children(branch);
            if state == ItemState::Merged
                && let Some(form) = &self.revert_form
            {
                return vstack(0.)
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(bg))
                    .bg(color(p.bg_default))
                    .overflow_hidden()
                    .child(head.border_0().rounded(px(0.)))
                    .child(div().h(px(1.)).w_full().bg(color(p.border_muted)))
                    .child(self.revert_form(form, cx))
                    .into_any_element();
            }
            return head.into_any_element();
        }

        let section = |icon: Octicon, tint: u32, title: String, text: String| {
            let words = vstack(2.)
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .when(!text.is_empty(), |d| d.child(div().text_color(color(p.fg_muted)).child(text)));
            hstack(12.).p(px(16.)).child(octicon(icon, tint).size(px(20.))).child(words)
        };
        let line = || div().h(px(1.)).w_full().bg(color(p.border_muted));
        let mut parts: Vec<AnyElement> = vec![];

        let review = match extra.review_decision.as_deref() {
            Some("APPROVED") => {
                Some((Octicon::CheckCircleFill, p.fg_success, "Changes approved", "A reviewer approved this."))
            }
            Some("CHANGES_REQUESTED") => {
                Some((Octicon::FileDiff, p.fg_danger, "Changes requested", "A reviewer wants changes before merging."))
            }
            Some("REVIEW_REQUIRED") => Some((
                Octicon::Eye,
                p.fg_attention,
                "Review required",
                "Someone with write access has to approve this before it can be merged.",
            )),
            _ => None,
        };
        if let Some((icon, tint, title, text)) = review {
            parts.push(section(icon, tint, title.into(), text.into()).into_any_element());
        }

        let checks = &self.model.checks;
        if !checks.is_empty() {
            let any = |outcome| checks.iter().any(|c| c.outcome == outcome);
            let (icon, tint, title) = if any(Outcome::Failed) {
                (Octicon::XCircleFill, p.fg_danger, "Some checks were not successful")
            } else if any(Outcome::Running) || any(Outcome::Queued) {
                (Octicon::Clock, p.fg_attention, "Some checks haven't completed yet")
            } else {
                (Octicon::CheckCircleFill, p.fg_success, "All checks have passed")
            };
            let shown = self.checks_shown;
            let toggle = Button::new("toggle-checks").ghost().label(if shown { "Hide" } else { "Show" }).on_click(
                cx.listener(|this, _, _, cx| {
                    this.checks_shown = !this.checks_shown;
                    this.list.remeasure();
                    cx.notify();
                }),
            );
            let mut part = vstack(0.).child(section(icon, tint, title.into(), summary(checks)).child(toggle));
            if shown {
                part = part.child(line()).children(self.check_rows(cx));
            }
            parts.push(part.into_any_element());
        }

        let can_write = self.can_write();
        let has_extra = self.model.extra.pull_request.is_some();
        let merge_state = extra.merge_state_status.as_str();
        let draft = state == ItemState::Draft;
        let entry = extra.merge_queue_entry.clone().unwrap_or_default();
        let queue_text = match (entry.position, entry.estimated_time_to_merge) {
            (Some(at), Some(left)) => format!("Number {at} in line, about {} to go.", minutes(left)),
            (Some(at), None) => format!("Number {at} in line."),
            _ => "GitHub merges it when it's its turn.".into(),
        };
        let ready = !draft
            && !extra.is_in_merge_queue
            && has_extra
            && extra.mergeable == "MERGEABLE"
            && matches!(merge_state, "CLEAN" | "UNSTABLE" | "HAS_HOOKS");
        let checking = !draft
            && !extra.is_in_merge_queue
            && (!has_extra
                || ((merge_state.is_empty() || merge_state == "UNKNOWN") && extra.mergeable != "CONFLICTING")
                || ((extra.mergeable.is_empty() || extra.mergeable == "UNKNOWN")
                    && !matches!(merge_state, "BLOCKED" | "DIRTY" | "BEHIND")));
        let base = self.model.pull.as_ref().map(|pull| pull.base.name.clone());
        let blocked = !draft && merge_state == "BLOCKED" && !extra.is_in_merge_queue;
        let why = base.filter(|_| blocked).map(|base| {
            let (account, repo) = (self.subject.account, self.subject.repo.clone());
            Button::new("why-blocked").label("Show the rules").on_click(move |_, window, cx| {
                branch_rules::open(account, &repo, &base, Why::Merge, window, cx);
            })
        });
        let update_btn = self.update_branch_control(&offers, cx);
        let state_part = if extra.is_in_merge_queue {
            let block = section(Octicon::GitMergeQueue, p.fg_attention, "In the merge queue".into(), queue_text);
            let link = if let Some(route) = self.queue_route() {
                crate::bits::leads_to(
                    block.id("merge-queue").aria_label("In the merge queue"),
                    self.subject.account,
                    route,
                )
                .into_any_element()
            } else {
                block.into_any_element()
            };
            vstack(0.).child(link).children(update_btn).into_any_element()
        } else if ready {
            section(
                Octicon::CheckCircleFill,
                p.fg_success,
                "No conflicts with the base branch".into(),
                "Merging can happen automatically.".into(),
            )
            .children(update_btn)
            .into_any_element()
        } else if checking {
            section(Octicon::Clock, p.fg_muted, "Checking whether this can be merged".into(), String::new())
                .children(update_btn)
                .into_any_element()
        } else {
            let (icon, tint, title) = match (draft, extra.mergeable.as_str(), merge_state) {
                (true, _, _) => (Octicon::GitPullRequestDraft, p.fg_muted, "This is still a draft"),
                (_, "CONFLICTING", _) | (_, _, "DIRTY") => {
                    (Octicon::Alert, p.fg_attention, "This branch has conflicts")
                }
                (_, _, "BEHIND") => (Octicon::Alert, p.fg_attention, "This branch is out of date"),
                _ => (Octicon::XCircleFill, p.fg_danger, "Merging is blocked"),
            };
            let head = hstack(12.)
                .child(octicon(icon, tint).size(px(20.)))
                .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(why)
                .children(update_btn);
            vstack(10.).p(px(16.)).child(head).child(self.blocker_list(cx)).into_any_element()
        };
        parts.push(state_part);
        parts.extend(self.resolve_control(cx));

        parts.extend(self.watch_part(cx));

        let stack_plan = self.stack_merge_plan();
        if let Some(msg) = stack_plan.as_ref().and_then(|plan| plan.blocked_below.as_ref()) {
            let row = hstack(12.)
                .p(px(16.))
                .child(octicon(Octicon::Alert, p.fg_attention).size(px(20.)))
                .child(div().flex_1().min_w_0().child(msg.clone()));
            parts.push(row.into_any_element());
        }

        let track = self.model.merge_track.as_ref();
        if let Some(track) = track.filter(|t| t.status == sync::stacks::MergeTrackStatus::Failed) {
            let repo = self.subject.repo.clone();
            let number = self.subject.number;
            let account = self.subject.account;
            let dismiss = Button::new("dismiss-merge-failed").xsmall().label("Dismiss").on_click(move |_, _, cx| {
                sync::stacks::clear_merge_track(&crate::hub(cx).read(cx).store, account, &repo, number);
            });
            let row = hstack(12.)
                .p(px(16.))
                .bg(color(p.bg_danger_muted))
                .child(octicon(Octicon::Alert, p.fg_danger).size(px(20.)))
                .child(div().flex_1().min_w_0().child(track.message.clone()))
                .child(dismiss);
            parts.push(row.into_any_element());
        }

        let track_pending = track.is_some_and(|t| t.status == sync::stacks::MergeTrackStatus::Pending);
        if self.model.merging || track_pending {
            let row = hstack(8.).p(px(16.)).child(ui::Spinner::new()).child("Merging…");
            parts.push(row.into_any_element());
        } else if let Some(form) = &self.merge_form {
            parts.push(self.merge_form(form, cx).into_any_element());
        } else if draft && let Some(ready) = button("ready") {
            parts.push(hstack(8.).p(px(16.)).child(ready.button(cx)).into_any_element());
        } else if !draft && can_write && !self.methods().is_empty() {
            parts.push(self.merge_buttons(offers, &extra, cx).into_any_element());
        }

        let mut card = vstack(0.)
            .rounded(px(6.))
            .border_1()
            .border_color(color(if ready { p.border_success_emphasis } else { p.border_default }))
            .bg(color(p.bg_default))
            .overflow_hidden();
        for (i, part) in parts.into_iter().enumerate() {
            card = card.when(i > 0, |d| d.child(line())).child(part);
        }
        card.into_any_element()
    }

    /// Whether Copilot could watch this and fix what keeps it from merging. GitHub doesn't offer
    /// that for forks.
    pub(super) fn can_be_watched(&self, cx: &App) -> bool {
        let Some(pull) = &self.model.pull else { return false };
        let same_repo = pull.head.repo.as_ref().is_some_and(|r| r.full_name.eq_ignore_ascii_case(&self.subject.repo));
        pull.is_open() && same_repo && self.can_write() && self.has_copilot(cx)
    }

    /// What Copilot may do here by itself. It fixes, but it never merges.
    fn watch_part(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let watched = self.model.watched.as_ref()?;
        if !self.can_be_watched(cx) {
            return None;
        }
        let p = cx.palette();
        let allowed = watched.as_ref().map(|w| w.allowed_actions.clone()).unwrap_or_default();
        let act = |actions: Vec<String>| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.act(Edit::AgentMerge { actions: actions.clone() }, cx);
            })
        };
        let (title, text, button) = match watched {
            None => (
                "Copilot can watch this",
                "It starts working when a check fails or a conflict comes up. It never merges. This uses credits.",
                Button::new("watch")
                    .label("Watch and fix")
                    .on_click(act(agents::FIXES.iter().map(|(id, _)| id.to_string()).collect())),
            ),
            Some(_) => (
                "Copilot watches this",
                "It starts working by itself, and uses credits for it. It never merges.",
                Button::new("unwatch").label("Stop watching").on_click(act(vec![])),
            ),
        };
        let words = vstack(2.)
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(color(p.fg_muted)).child(text));
        let icon = octicon(Octicon::Agent, if watched.is_some() { p.fg_accent } else { p.fg_muted });
        let mut part = vstack(12.).p(px(16.)).child(hstack(12.).child(icon.size(px(20.))).child(words).child(button));
        let Some(watched) = watched else { return Some(part.into_any_element()) };

        // Only the one who turned it on may change what it may do. Everyone may stop it.
        let mine = watched.user.as_ref().is_none_or(|u| u.id == self.subject.account);
        for (id, name) in agents::FIXES {
            let on = allowed.iter().any(|a| a == id);
            let mut then: Vec<String> = allowed.iter().filter(|a| *a != id).cloned().collect();
            if !on {
                then.push(id.into());
            }
            let toggle =
                Switch::new(id).checked(on).disabled(!mine).on_click(cx.listener(move |this, _: &bool, _, cx| {
                    this.act(Edit::AgentMerge { actions: then.clone() }, cx);
                }));
            part = part.child(hstack(8.).pl(px(32.)).child(toggle).child(name));
        }
        if !mine {
            let text = "Someone else turned this on, so only they can change what Copilot may do.";
            part = part.child(div().pl(px(32.)).text_color(color(p.fg_muted)).child(text));
        }
        Some(part.into_any_element())
    }

    fn merge_buttons(&self, offers: Vec<Offer>, extra: &github::graph::PullExtra, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let method = self.method().to_string();
        let methods = self.methods();
        let view = cx.weak_entity();
        let queue = extra.is_merge_queue_enabled;
        let button = |id: &str| offers.iter().find(|offer| offer.id == id).cloned();
        if let Some(leave) = button("leave-queue") {
            return hstack(8.).p(px(16.)).bg(color(p.bg_muted)).child(leave.button(cx));
        }
        let stack_count = self.stack_merge_plan().map(|p| p.open_up_to_here.len()).unwrap_or(1);
        let main = match button("merge") {
            Some(offer) if stack_count > 1 => offer.button(cx).label(format!("Merge {stack_count} pull requests")),
            Some(offer) => offer.button(cx),
            None => Button::new("merge").disabled(true).label(if stack_count > 1 {
                format!("Merge {stack_count} pull requests")
            } else {
                match method.as_str() {
                    _ if queue => "Add to merge queue",
                    "MERGE" => "Merge pull request",
                    other => method_name(other),
                }
                .into()
            }),
        };
        let chosen = method;
        let pick = Button::new("merge-method").dropdown_caret(true).tooltip("Choose how to merge").dropdown_menu(
            move |mut menu, _, _| {
                for &method in &methods {
                    let view = view.clone();
                    let item = PopupMenuItem::new(method_name(method)).checked(method == chosen);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.merge_method = Some(method.into());
                            cx.notify();
                        });
                    }));
                }
                menu
            },
        );
        let auto = button("no-auto-merge").or(button("auto-merge")).map(|offer| offer.button(cx));
        let admin = button("merge-anyway").map(|offer| offer.button(cx).danger());
        let on = extra.auto_merge_request.is_some();
        let promise = match queue {
            true => "GitHub adds this to the merge queue once everything passes.",
            false => "GitHub merges this once everything passes.",
        };
        hstack(8.)
            .p(px(16.))
            .flex_wrap()
            .bg(color(p.bg_muted))
            .child(main.primary())
            .when(!queue, |d| d.child(pick))
            .children(auto)
            .children(admin)
            .when(on, |d| d.child(div().text_color(color(p.fg_muted)).child(promise)))
    }

    fn merge_form(&self, form: &MergeForm, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let rebase = form.method == "REBASE";
        let plan = self.stack_merge_plan();
        let blocked_below = plan.as_ref().is_some_and(|p| p.blocked_below.is_some());
        let stack_names = plan.filter(|plan| plan.open_up_to_here.len() > 1).map(|plan| {
            let list: Vec<String> = plan.open_up_to_here.iter().map(|n| format!("#{n}")).collect();
            format!("Merges {} pull requests: {}.", list.len(), list.join(", "))
        });
        let confirm = match form.method.as_str() {
            _ if form.bypass => "Merge without waiting",
            "SQUASH" => "Confirm squash and merge",
            "REBASE" => "Confirm rebase and merge",
            _ => "Confirm merge",
        };
        vstack(12.)
            .p(px(16.))
            .bg(color(p.bg_muted))
            .children(stack_names.map(|text| div().font_weight(FontWeight::MEDIUM).child(text)))
            .when(!rebase, |d| d.child(Input::new(&form.title)).child(Textarea::new(&form.message)))
            .when(form.bypass, |d| {
                let text = "The rules of this repository aren't met yet. You may merge anyway, because you manage it.";
                let icon = octicon(Octicon::Alert, p.fg_attention);
                d.child(hstack(8.).child(icon).child(div().flex_1().min_w_0().child(text)))
            })
            .when(rebase, |d| d.child("The commits are added to the base branch one by one, without a merge commit."))
            .child(
                hstack(8.)
                    .child(
                        Button::new("confirm-merge")
                            .map(|b| if form.bypass { b.danger() } else { b.primary() })
                            .disabled(blocked_below)
                            .label(confirm)
                            .on_click(cx.listener(|this, _, _, cx| this.merge(cx))),
                    )
                    .child(Button::new("cancel-merge").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.merge_form = None;
                        this.list.remeasure();
                        cx.notify();
                    }))),
            )
    }
}
