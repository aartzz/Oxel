use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use git::{Change, GitError, Repo, Rewriting, RewrittenCommit, UndoEntry, valid_date};
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Input, InputEvent, InputState, Textarea, TextareaState,
    WindowExt, color,
};

use super::{
    BusyOp, LocalPage, LocalTab,
    remotes::{counted, listed},
};
use crate::bits::{hstack, vstack};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RewriteKind {
    Message,
    Author,
    Squash,
    Split,
    MoveFiles,
    Drop,
}

pub(super) fn undo_banner_text(entry: &UndoEntry) -> String {
    let action = match entry.what.as_str() {
        "message" => "Changed the message of an earlier commit",
        "author" => "Changed the author of an earlier commit",
        "squash" => "Squashed commits",
        "drop" => "Dropped commits",
        "split" => "Split a commit",
        "move files" => "Moved files between commits",
        _ => "Rewrote commits",
    };
    let mut text = format!("{action} on {}", entry.branch);
    if !entry.also.is_empty() {
        text.push_str(&format!(", and {} moved along", counted(entry.also.len(), "branch", "branches")));
    }
    format!("{text}.")
}

fn consequences(seen: &Rewriting) -> String {
    let names = |branches: &[String]| match branches {
        [a, b] => format!("{a} and {b}"),
        _ => listed(branches, 3),
    };
    let mut text = if seen.commits.len() > 1 {
        format!("{} commits get new SHAs.", seen.count)
    } else if seen.count > 1 {
        format!("This commit and the {} after it get new SHAs.", seen.count - 1)
    } else {
        "This commit gets a new SHA.".into()
    };
    text.push_str(" Undo brings back how it was.");
    if !seen.along.is_empty() {
        let verb = if seen.along.len() == 1 { "moves" } else { "move" };
        text.push_str(&format!(" {} {verb} along.", names(&seen.along)));
    }
    if !seen.staying.is_empty() {
        let verb = if seen.staying.len() == 1 { "keeps" } else { "keep" };
        text.push_str(&format!(" {} {verb} the commits as they are now.", names(&seen.staying)));
    }
    text
}

fn joined(commits: &[RewrittenCommit]) -> String {
    commits.iter().map(|c| c.message.trim_end()).collect::<Vec<_>>().join("\n\n")
}

fn short(oid: &str) -> &str {
    oid.get(..7).unwrap_or(oid)
}

struct Plan {
    kind: RewriteKind,
    seen: Rewriting,
    source: usize,
}

impl Plan {
    fn commit(&self) -> &RewrittenCommit {
        &self.seen.commits[self.source]
    }
    fn destination(&self) -> &RewrittenCommit {
        &self.seen.commits[1 - self.source]
    }
    fn title(&self) -> String {
        let id = short(&self.commit().oid);
        match self.kind {
            RewriteKind::Message => format!("Change the message of {id}"),
            RewriteKind::Author => format!("Change the author of {id}"),
            RewriteKind::Squash => format!("Make {} commits one", self.seen.commits.len()),
            RewriteKind::Split => format!("Split {id} into two commits"),
            RewriteKind::MoveFiles => format!("Move files from {id} to {}", short(&self.destination().oid)),
            RewriteKind::Drop => format!("Drop {id}?"),
        }
    }
    fn button(&self) -> (&'static str, bool) {
        match self.kind {
            RewriteKind::Drop => ("Drop commit", true),
            _ if self.seen.pushed.is_some() => ("Rewrite anyway", true),
            RewriteKind::Message => ("Change message", false),
            RewriteKind::Author => ("Change author", false),
            RewriteKind::Squash => ("Squash", false),
            RewriteKind::Split => ("Split", false),
            RewriteKind::MoveFiles => ("Move files", false),
        }
    }
    /// The old date may be one that a new one can't be, such as one from 1970.
    fn date_fits(&self, date: &str) -> bool {
        date == self.commit().date || valid_date(date)
    }
    fn change(&self, values: &[String], picked: &BTreeSet<String>) -> Option<Change> {
        let old = self.commit();
        let some_files = !picked.is_empty() && picked.len() < old.files.len();
        let files = || picked.iter().cloned().collect();
        let message = |s: &str| !s.trim().is_empty() && !s.contains('\0');
        match (self.kind, values) {
            (RewriteKind::Message, [s]) if message(s) && s != &old.message => Some(Change::Message(s.clone())),
            (RewriteKind::Squash, [s]) if message(s) => Some(Change::Squash(s.clone())),
            (RewriteKind::Author, [name, email, date]) => {
                let (name, email) = (name.trim(), email.trim());
                let bad = |s: &str| s.is_empty() || s.contains(|c: char| c.is_control() || matches!(c, '<' | '>'));
                if bad(name) || bad(email) || !self.date_fits(date) {
                    return None;
                }
                let date = (date != &old.date).then(|| date.clone());
                (name != old.author || email != old.email || date.is_some()).then(|| Change::Author {
                    name: name.into(),
                    email: email.into(),
                    date,
                })
            }
            (RewriteKind::Split, [first, second]) if some_files && message(first) && message(second) => {
                Some(Change::Split { files: files(), first: first.clone(), second: second.clone() })
            }
            (RewriteKind::MoveFiles, []) if some_files => {
                Some(Change::MoveFiles { files: files(), from: old.oid.clone(), to: self.destination().oid.clone() })
            }
            (RewriteKind::Drop, []) => Some(Change::Drop),
            _ => None,
        }
    }
}

impl LocalPage {
    pub(super) fn open_rewrite(&mut self, kind: RewriteKind, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(kind, RewriteKind::Squash | RewriteKind::MoveFiles) {
            return self.preview_rewrite(kind, vec![oid], window, cx);
        }
        self.look_first(
            BusyOp::Rebase,
            Repo::rewritable,
            move |mut commits, window, cx| {
                if !commits.iter().any(|(id, _)| id == &oid) {
                    window.push_notification(
                        ui::Notification::info(
                            "This commit can't be changed. It isn't on this branch, or a merge came after it.",
                        ),
                        cx,
                    );
                    return;
                }
                let title = if kind == RewriteKind::Squash {
                    "Which commits become one?".into()
                } else {
                    commits.retain(|(id, _)| id != &oid);
                    format!("Move files from {} to which commit?", short(&oid))
                };
                let page = cx.weak_entity();
                let picker = cx.new(|_| Picker { page, kind, commits, chosen: BTreeSet::from([oid]) });
                window
                    .open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(px(560.)).child(picker.clone()));
            },
            window,
            cx,
        );
    }

    fn preview_rewrite(&mut self, kind: RewriteKind, oids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let from = oids[0].clone();
        self.look_first(
            BusyOp::Rebase,
            move |repo| repo.look_at_rewriting(&oids),
            move |seen, window, cx| {
                let Some(source) = seen.commits.iter().position(|c| c.oid == from) else { return };
                let plan = Plan { kind, seen, source };
                if plan.commit().files.len() <= 1 {
                    let notice = match kind {
                        RewriteKind::Split => Some("This commit changes only one file, so there is nothing to split."),
                        RewriteKind::MoveFiles => {
                            Some("This commit changes only one file. Squash the two commits instead.")
                        }
                        _ => None,
                    };
                    if let Some(text) = notice {
                        window.push_notification(ui::Notification::info(text), cx);
                        return;
                    }
                }
                let title = plan.title();
                let page = cx.weak_entity();
                let form = cx.new(|cx| Form::new(page, plan, window, cx));
                window.open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(px(560.)).child(form.clone()));
            },
            window,
            cx,
        );
    }

    fn run_rewrite(&mut self, seen: Rewriting, change: Change, cx: &mut Context<Self>) {
        let started = Arc::new(AtomicBool::new(false));
        let flag = started.clone();
        self.run_mutation_then(
            BusyOp::Rebase,
            true,
            move |repo| {
                let result = repo.rewrite(&seen, &change);
                if result.is_err() && repo.operation().ok().flatten().is_some() {
                    flag.store(true, Ordering::Relaxed);
                }
                result
            },
            move |this, result, _| {
                if let Err(err) = result
                    && (started.load(Ordering::Relaxed) || matches!(err, GitError::Conflict(_)))
                {
                    this.tab = LocalTab::Changes;
                    this.branch_picker_open = false;
                }
                false
            },
            cx,
        );
    }
}

struct Picker {
    page: WeakEntity<LocalPage>,
    kind: RewriteKind,
    commits: Vec<(String, String)>,
    chosen: BTreeSet<String>,
}

impl Picker {
    fn next(&self, target: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page.clone();
        let kind = self.kind;
        let chosen = self.chosen.iter().cloned().chain(target).collect();
        window.close_dialog(cx);
        window.defer(cx, move |window, cx| {
            let _ = page.update(cx, |this, cx| this.preview_rewrite(kind, chosen, window, cx));
        });
    }
}

fn cancel() -> Button {
    Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx))
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let mut rows = vstack(5.)
            .id("commits")
            .max_h((window.viewport_size().height - px(200.)).min(px(360.)))
            .overflow_y_scroll();
        for (i, (oid, subject)) in self.commits.iter().enumerate() {
            let label = format!("{}  {subject}", short(oid));
            let id = oid.clone();
            if self.kind == RewriteKind::Squash {
                rows =
                    rows.child(Checkbox::new(("commit", i)).label(label).checked(self.chosen.contains(oid)).on_change(
                        cx.listener(move |this, on: &bool, _, cx| {
                            if *on {
                                this.chosen.insert(id.clone());
                            } else {
                                this.chosen.remove(&id);
                            }
                            cx.notify();
                        }),
                    ));
            } else {
                rows = rows.child(
                    div()
                        .id(("target", i))
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .w_full()
                        .flex_none()
                        .truncate()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.next(Some(id.clone()), window, cx);
                        })),
                );
            }
        }
        let buttons = hstack(8.).justify_end().child(cancel()).when(self.kind == RewriteKind::Squash, |row| {
            row.child(
                Button::new("next")
                    .primary()
                    .label("Next")
                    .disabled(self.chosen.len() < 2)
                    .on_click(cx.listener(|this, _, window, cx| this.next(None, window, cx))),
            )
        });
        vstack(12.).child(rows).child(buttons)
    }
}

struct Form {
    page: WeakEntity<LocalPage>,
    plan: Option<Plan>,
    inputs: Vec<(&'static str, Entity<InputState>)>,
    messages: Vec<(&'static str, Entity<TextareaState>)>,
    picked: BTreeSet<String>,
}

impl Form {
    fn new(page: WeakEntity<LocalPage>, plan: Plan, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let old = plan.commit();
        let mut inputs = vec![];
        let mut messages = vec![];
        if plan.kind == RewriteKind::Author {
            for (label, value) in [("Name", &old.author), ("Email", &old.email), ("Date", &old.date)] {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(value.clone()));
                cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
                inputs.push((label, input));
            }
        }
        let mut area = |label, text, min, max| {
            let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(min, max).default_value(text));
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            messages.push((label, input));
        };
        match plan.kind {
            RewriteKind::Message => area("Message", old.message.clone(), 4, 14),
            RewriteKind::Squash => area("Message", joined(&plan.seen.commits), 4, 14),
            RewriteKind::Split => {
                area("First message", old.message.clone(), 1, 6);
                area("Second message", old.message.clone(), 1, 6);
            }
            _ => {}
        }
        Self { page, plan: Some(plan), inputs, messages, picked: BTreeSet::new() }
    }
    fn values(&self, cx: &App) -> Vec<String> {
        self.inputs
            .iter()
            .map(|(_, i)| i.read(cx).value().to_string())
            .chain(self.messages.iter().map(|(_, i)| i.read(cx).value().to_string()))
            .collect()
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.plan.as_ref().and_then(|p| p.change(&self.values(cx), &self.picked)) else { return };
        let Some(plan) = self.plan.take() else { return };
        window.close_dialog(cx);
        let _ = self.page.update(cx, |page, cx| page.run_rewrite(plan.seen, change, cx));
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(plan) = &self.plan else { return vstack(0.) };
        let p = cx.palette();
        let values = self.values(cx);
        let mut body = vstack(8.);
        let subject = |c: &RewrittenCommit| c.message.lines().next().unwrap_or_default().to_owned();
        match plan.kind {
            RewriteKind::Squash => {
                for c in &plan.seen.commits {
                    body = body.child(subject(c));
                }
            }
            RewriteKind::Drop => {
                body = body.child(subject(plan.commit())).child("Its changes disappear from the branch.")
            }
            RewriteKind::Split | RewriteKind::MoveFiles => {
                if plan.kind == RewriteKind::Split {
                    body = body.child("Checked files go into the first commit, the others into the second.");
                } else {
                    body = body
                        .child(format!("From {}", subject(plan.commit())))
                        .child(format!("To {}", subject(plan.destination())));
                }
                for (i, file) in plan.commit().files.iter().enumerate() {
                    let path = file.path.clone();
                    let label = file.old_path.as_ref().map_or_else(|| path.clone(), |old| format!("{old} → {path}"));
                    body = body.child(
                        Checkbox::new(("file", i)).label(label).checked(self.picked.contains(&path)).on_change(
                            cx.listener(move |this, on: &bool, _, cx| {
                                if *on {
                                    this.picked.insert(path.clone());
                                } else {
                                    this.picked.remove(&path);
                                }
                                cx.notify();
                            }),
                        ),
                    );
                }
            }
            _ => {}
        }
        for (label, input) in &self.inputs {
            body = body.child(*label).child(Input::new(input).aria_label(*label));
        }
        if plan.kind == RewriteKind::Author && !plan.date_fits(&values[2]) {
            body =
                body.child(div().text_color(color(p.fg_attention)).child("Write it as in 2026-12-26 14:30:00 +0100."));
        }
        for (label, input) in &self.messages {
            if plan.kind == RewriteKind::Split {
                body = body.child(*label);
            }
            body = body.child(Textarea::new(input).aria_label(*label));
        }
        body = body.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(consequences(&plan.seen)));
        if let Some(remote) = &plan.seen.pushed {
            body = body.child(div().text_size(px(12.)).text_color(color(p.fg_attention)).child(format!(
                "It is on {remote} already. Pushing needs a force push then, and others who have it get both versions."
            )));
        }
        let (label, danger) = plan.button();
        let ok = Button::new("rewrite").label(label).disabled(plan.change(&values, &self.picked).is_none());
        let ok = if danger { ok.danger() } else { ok.primary() };
        vstack(12.)
            .child(
                div()
                    .id("rewrite-content")
                    .max_h(window.viewport_size().height - px(200.))
                    .overflow_y_scroll()
                    .child(body.flex_none()),
            )
            .child(
                hstack(8.)
                    .justify_end()
                    .child(cancel())
                    .child(ok.on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RewriteKind::*;
    use core::prelude::v1::test;
    use git::{FileChange, Kind, Moved};

    const DATE: &str = "2026-12-26 14:30:00 +0100";
    fn plan(kind: RewriteKind) -> Plan {
        let commit = |oid: &str, message: &str| RewrittenCommit {
            oid: oid.into(),
            message: message.into(),
            author: "Jo".into(),
            email: "j@example.org".into(),
            date: DATE.into(),
            files: ["a", "b"].map(|path| FileChange { path: path.into(), old_path: None, kind: Kind::Modified }).into(),
        };
        let mut commits = vec![commit("1a2b3c456", "First\n\nBody")];
        if matches!(kind, Squash | MoveFiles) {
            commits.push(commit("5d6e7f890", "Second"));
        }
        Plan {
            kind,
            source: 0,
            seen: Rewriting {
                commits,
                branch: "main".into(),
                head: "head".into(),
                count: 4,
                pushed: None,
                along: vec![],
                staying: vec![],
            },
        }
    }

    #[test]
    fn explains_range_and_other_branches() {
        let mut seen = plan(Message).seen;
        assert_eq!(consequences(&seen), "This commit and the 3 after it get new SHAs. Undo brings back how it was.");
        seen.count = 1;
        assert_eq!(consequences(&seen), "This commit gets a new SHA. Undo brings back how it was.");
        seen = plan(Squash).seen;
        seen.along = vec!["a".into(), "b".into()];
        seen.staying = vec!["old-work".into()];
        assert_eq!(
            consequences(&seen),
            "4 commits get new SHAs. Undo brings back how it was. a and b move along. \
 old-work keeps the commits as they are now."
        );
        seen.staying = ["one", "two", "three", "four"].map(String::from).into();
        assert!(consequences(&seen).contains("one, two, three and 1 more keep"));
    }

    #[test]
    fn titles_and_buttons() {
        for (kind, title, label) in [
            (Message, "Change the message of 1a2b3c4", "Change message"),
            (Author, "Change the author of 1a2b3c4", "Change author"),
            (Squash, "Make 2 commits one", "Squash"),
            (Split, "Split 1a2b3c4 into two commits", "Split"),
            (MoveFiles, "Move files from 1a2b3c4 to 5d6e7f8", "Move files"),
            (Drop, "Drop 1a2b3c4?", "Drop commit"),
        ] {
            let mut p = plan(kind);
            assert_eq!(p.title(), title);
            assert_eq!(p.button(), (label, kind == Drop));
            p.seen.pushed = Some("origin/main".into());
            assert_eq!(p.button(), (if kind == Drop { label } else { "Rewrite anyway" }, true));
        }
    }

    #[test]
    fn messages_and_drop() {
        let none = BTreeSet::new();
        let p = plan(Message);
        assert_eq!(p.change(&[p.commit().message.clone()], &none), None);
        assert_eq!(p.change(&[" ".into()], &none), None);
        assert_eq!(p.change(&["New".into()], &none), Some(Change::Message("New".into())));
        let p = plan(Squash);
        let text = joined(&p.seen.commits);
        assert_eq!(text, "First\n\nBody\n\nSecond");
        assert_eq!(p.change(&["".into()], &none), None);
        assert_eq!(p.change(std::slice::from_ref(&text), &none), Some(Change::Squash(text.clone())));
        assert_eq!(plan(Drop).change(&[], &none), Some(Change::Drop));
    }

    #[test]
    fn author_needs_a_valid_change() {
        let p = plan(Author);
        let change =
            |name: &str, email: &str, date: &str| p.change(&[name.into(), email.into(), date.into()], &BTreeSet::new());
        let email = "j@example.org";
        assert_eq!(change("Jo", email, DATE), None);
        assert_eq!(change("", email, DATE), None);
        assert_eq!(change("Jo", "<bad>", DATE), None);
        assert_eq!(change("Jane", email, "tomorrow"), None);
        assert_eq!(
            change("Jane", email, DATE),
            Some(Change::Author { name: "Jane".into(), email: email.into(), date: None })
        );
        let date = "2026-12-25 12:00:00 +0000";
        assert_eq!(
            change("Jo", email, date),
            Some(Change::Author { name: "Jo".into(), email: email.into(), date: Some(date.into()) })
        );
    }

    #[test]
    fn file_selection_and_direction() {
        let mut moves = plan(MoveFiles);
        moves.source = 1;
        let split = plan(Split);
        let messages = ["first".into(), "second".into()];
        for picked in [BTreeSet::new(), BTreeSet::from(["a".into(), "b".into()])] {
            assert_eq!(moves.change(&[], &picked), None);
            assert_eq!(split.change(&messages, &picked), None);
        }
        let picked = BTreeSet::from(["a".into()]);
        assert_eq!(split.change(&["".into(), "b".into()], &picked), None);
        assert_eq!(split.change(&["a".into(), " ".into()], &picked), None);
        assert_eq!(
            split.change(&messages, &picked),
            Some(Change::Split { files: vec!["a".into()], first: "first".into(), second: "second".into() })
        );
        assert_eq!(
            moves.change(&[], &picked),
            Some(Change::MoveFiles { files: vec!["a".into()], from: "5d6e7f890".into(), to: "1a2b3c456".into() })
        );
    }

    #[test]
    fn banners() {
        for (what, action) in [
            ("message", "Changed the message of an earlier commit"),
            ("author", "Changed the author of an earlier commit"),
            ("squash", "Squashed commits"),
            ("drop", "Dropped commits"),
            ("split", "Split a commit"),
            ("move files", "Moved files between commits"),
        ] {
            let mut entry = UndoEntry {
                what: what.into(),
                branch: "main".into(),
                old_oid: "a".into(),
                new_oid: "b".into(),
                time: 0,
                also: vec![],
                with_staged: None,
            };
            assert_eq!(undo_banner_text(&entry), format!("{action} on main."));
            entry.also.push(Moved { branch: "feat".into(), old_oid: "a".into(), new_oid: "b".into() });
            assert_eq!(undo_banner_text(&entry), format!("{action} on main, and 1 branch moved along."));
        }
    }
}
