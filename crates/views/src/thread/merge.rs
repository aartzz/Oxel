//! The box that says whether a pull request can be merged, and merges it.

use gpui_kit::{prelude::*, *};
use store::ItemState;
use sync::{Edit, Remark, Suggestion, agents};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputState, Octicon, PopupMenuItem, Switch,
    Textarea, TextareaState, WindowExt, badge, color, octicon,
};

use super::{MergeForm, ThreadPage, checks::summary, model::Outcome};
use crate::{
    bits::{hstack, vstack},
    branch_rules::{self, Why},
};

fn method_name(method: &str) -> &'static str {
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

impl ThreadPage {
    fn methods(&self) -> Vec<&'static str> {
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
    fn method(&self) -> &str {
        let methods = self.methods();
        let wanted = self.merge_method.as_deref().or(self.model.extra.viewer_default_merge_method.as_deref());
        methods.iter().find(|m| Some(**m) == wanted).or(methods.first()).copied().unwrap_or("MERGE")
    }

    fn open_merge_form(&mut self, bypass: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pull) = &self.model.pull else { return };
        let method = self.method().to_string();
        let head = pull.head.label.as_deref().unwrap_or(&pull.head.name).replace(':', "/");
        let (title, message) = match method.as_str() {
            "MERGE" => (format!("Merge pull request #{} from {head}", pull.number), pull.title.clone()),
            _ => (format!("{} (#{})", pull.title, pull.number), String::new()),
        };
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

    fn merge(&mut self, cx: &mut Context<Self>) {
        let (Some(form), sha) = (self.merge_form.take(), self.model.sha().to_string()) else { return };
        let edit = Edit::Merge {
            method: form.method.to_lowercase(),
            title: form.title.read(cx).value().to_string(),
            message: form.message.read(cx).value().to_string(),
            sha,
        };
        self.act(edit, cx);
        self.list.remeasure();
        cx.notify();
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
            let branch_btn = self.branch_lifecycle_button(cx);
            return finished(icon, white, bg, title, text).children(branch_btn).into_any_element();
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
        let merge_state = extra.merge_state_status.as_str();
        let draft = state == ItemState::Draft;
        let entry = extra.merge_queue_entry.clone().unwrap_or_default();
        let queue_text = match (entry.position, entry.estimated_time_to_merge) {
            (Some(at), Some(left)) => format!("Number {at} in line, about {} to go.", minutes(left)),
            (Some(at), None) => format!("Number {at} in line."),
            _ => "GitHub merges it when it's its turn.".into(),
        };
        let (icon, tint, title, text) = match (extra.mergeable.as_str(), merge_state) {
            _ if draft => (
                Octicon::GitPullRequestDraft,
                p.fg_muted,
                "This is still a draft",
                "It can't be merged until it's marked as ready for review.",
            ),
            _ if extra.is_in_merge_queue => {
                (Octicon::GitMergeQueue, p.fg_attention, "In the merge queue", queue_text.as_str())
            }
            ("CONFLICTING", _) | (_, "DIRTY") => (
                Octicon::Alert,
                p.fg_attention,
                "This branch has conflicts",
                "They have to be resolved before it can be merged.",
            ),
            (_, "BLOCKED") => (
                Octicon::XCircleFill,
                p.fg_danger,
                "Merging is blocked",
                "The repository's rules for reviews or checks aren't met yet.",
            ),
            (_, "BEHIND") => (
                Octicon::Alert,
                p.fg_attention,
                "This branch is out of date",
                "It has to be updated with the base branch.",
            ),
            ("MERGEABLE", _) => (
                Octicon::CheckCircleFill,
                p.fg_success,
                "No conflicts with the base branch",
                "Merging can happen automatically.",
            ),
            _ => (Octicon::Clock, p.fg_muted, "Checking whether this can be merged", ""),
        };
        let can_update = merge_state == "BEHIND" && (self.can_push() || extra.viewer_can_update);
        let update_btn = can_update.then(|| {
            let sha = self.model.sha().to_string();
            Button::new("update-branch").label("Update branch").disabled(sha.is_empty()).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.act(Edit::UpdateBranch { expected_head: sha.clone() }, cx);
                },
            ))
        });
        let base = self.model.pull.as_ref().map(|pull| pull.base.name.clone());
        let blocked = !draft && merge_state == "BLOCKED" && !extra.is_in_merge_queue;
        let why = base.filter(|_| blocked).map(|base| {
            let (account, repo) = (self.subject.account, self.subject.repo.clone());
            Button::new("why-blocked").label("Show the rules").on_click(move |_, window, cx| {
                branch_rules::open(account, &repo, &base, Why::Merge, window, cx);
            })
        });
        let state = section(icon, tint, title.into(), text.into()).children(why).children(update_btn);
        parts.push(state.into_any_element());

        parts.extend(self.watch_part(cx));

        let ready = matches!(merge_state, "CLEAN" | "UNSTABLE" | "HAS_HOOKS") && !draft;
        if self.model.merging {
            let row = hstack(8.).p(px(16.)).child(ui::Spinner::new()).child("Merging…");
            parts.push(row.into_any_element());
        } else if let Some(form) = &self.merge_form {
            parts.push(self.merge_form(form, cx).into_any_element());
        } else if draft && (can_write || extra.viewer_did_author) {
            let id = extra.id.clone();
            let button = Button::new("ready").label("Ready for review").on_click(cx.listener(move |this, _, _, cx| {
                this.act(Edit::Draft { pull: id.clone(), draft: false }, cx);
            }));
            parts.push(hstack(8.).p(px(16.)).child(button).into_any_element());
        } else if can_write && !self.methods().is_empty() {
            parts.push(self.merge_buttons(ready, &extra, cx).into_any_element());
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

    fn merge_buttons(&self, ready: bool, extra: &github::graph::PullExtra, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let method = self.method().to_string();
        let methods = self.methods();
        let view = cx.weak_entity();
        let queue = extra.is_merge_queue_enabled;
        let label = match method.as_str() {
            _ if queue => "Add to merge queue",
            "MERGE" => "Merge pull request",
            other => method_name(other),
        };
        let chosen = method.clone();
        let main = Button::new("merge")
            .primary()
            .label(label)
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.open_merge_form(false, window, cx)));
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
        let pull = extra.id.clone();
        let into_queue = |queued| {
            let (pull, sha) = (pull.clone(), self.model.sha().to_string());
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.act(Edit::Queue { pull: pull.clone(), queued, sha: sha.clone() }, cx);
            })
        };
        if extra.is_in_merge_queue {
            let leave = Button::new("leave-queue").label("Remove from queue").on_click(into_queue(false));
            return hstack(8.).p(px(16.)).bg(color(p.bg_muted)).child(leave);
        }
        let main = if queue { main.on_click(into_queue(true)) } else { main };
        let admin = !ready && extra.viewer_can_merge_as_admin && extra.mergeable == "MERGEABLE";
        let admin = admin.then(|| {
            Button::new("merge-anyway")
                .danger()
                .label("Merge without waiting…")
                .on_click(cx.listener(|this, _, window, cx| this.open_merge_form(true, window, cx)))
        });
        let auto = match &extra.auto_merge_request {
            Some(_) if extra.viewer_can_disable_auto_merge => {
                Some(Button::new("no-auto-merge").label("Turn off auto-merge").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.act(Edit::AutoMerge { pull: pull.clone(), method: None }, cx);
                    },
                )))
            }
            None if !ready && extra.viewer_can_enable_auto_merge => Some(
                Button::new("auto-merge").label("Merge when ready").on_click(cx.listener(move |this, _, _, cx| {
                    this.act(Edit::AutoMerge { pull: pull.clone(), method: Some(method.clone()) }, cx);
                })),
            ),
            _ => None,
        };
        let on = extra.auto_merge_request.is_some();
        let promise = match queue {
            true => "GitHub adds this to the merge queue once everything passes.",
            false => "GitHub merges this once everything passes.",
        };
        hstack(8.)
            .p(px(16.))
            .flex_wrap()
            .bg(color(p.bg_muted))
            .child(main)
            .when(!queue, |d| d.child(pick))
            .children(auto)
            .children(admin)
            .when(on, |d| d.child(div().text_color(color(p.fg_muted)).child(promise)))
    }

    fn merge_form(&self, form: &MergeForm, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let rebase = form.method == "REBASE";
        let confirm = match form.method.as_str() {
            _ if form.bypass => "Merge without waiting",
            "SQUASH" => "Confirm squash and merge",
            "REBASE" => "Confirm rebase and merge",
            _ => "Confirm merge",
        };
        vstack(12.)
            .p(px(16.))
            .bg(color(p.bg_muted))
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

    /// "Delete branch" or "Restore branch" on merged/closed PRs whose head branch lives in this repo.
    fn branch_lifecycle_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        if !self.can_push() {
            return None;
        }
        let pull = self.model.pull.as_ref()?;
        let same_repo = pull.head.repo.as_ref().is_some_and(|r| r.full_name.eq_ignore_ascii_case(&self.subject.repo));
        if !same_repo || pull.head.name.is_empty() || pull.head.sha.is_empty() {
            return None;
        }
        let branches = self.model.branches.as_ref()?;
        let name = pull.head.name.clone();
        let sha = pull.head.sha.clone();
        let default_branch =
            self.model.templates.as_ref().and_then(|t| t.default_branch_ref.as_ref()).map(|r| r.name.as_str());
        if default_branch == Some(name.as_str()) {
            return None;
        }
        if let Some(existing) = branches.iter().find(|b| b.name == name) {
            if existing.protected {
                return None;
            }
            Some(Button::new("delete-branch").label("Delete branch").on_click(cx.listener(move |this, _, _, cx| {
                this.act(Edit::DeleteBranch { name: name.clone(), sha: sha.clone() }, cx);
            })))
        } else {
            Some(Button::new("restore-branch").label("Restore branch").on_click(cx.listener(move |this, _, _, cx| {
                this.act(Edit::RestoreBranch { name: name.clone(), sha: sha.clone() }, cx);
            })))
        }
    }
}
