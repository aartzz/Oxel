//! The commit message, branch drafts and checks before committing.

use super::{BusyOp, LocalPage, LocalTab, changes::GroupedFiles};
use crate::{
    bits::{hstack, vstack},
    hub,
};
use git::{Check, CommitAs, CommitOptions, Committed, Counts, Finding, Findings, Person, Repo, Stop, Template};
use gpui_kit::{prelude::*, *};
use std::{path::Path, time::Duration};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState,
    Octicon, Switch, Textarea, TextareaState, WindowExt, color, menu_item,
};

#[derive(Default, PartialEq)]
pub(super) struct Info {
    who: Option<CommitAs>,
    template: Template,
    unreadable: bool,
    messages: Vec<String>,
    hooks: bool,
    pub(super) signed: Option<git::SignWith>,
    /// The branch that pull requests go to, usually.
    pub(super) default_branch: Option<String>,
}
impl Info {
    pub(super) fn read(repo: &Repo) -> Self {
        let template = repo.message_template();
        Self {
            messages: repo.last_messages(10).unwrap_or_default(),
            who: repo.commit_as().ok(),
            unreadable: template.is_err(),
            hooks: repo.has_commit_hooks(),
            signed: repo.signs_with().ok().flatten(),
            default_branch: repo.default_branch("origin"),
            template: template.ok().flatten().unwrap_or_default(),
        }
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Draft {
    message: String,
    people: Vec<(String, String)>,
}

pub(super) struct Form {
    input: Entity<TextareaState>,
    pub(super) info: Info,
    pub(super) pending: Option<Info>,
    key: Option<String>,
    save: Option<Task<()>>,
    amend: bool,
    sign: bool,
    authors: Vec<Person>,
    picker: Option<Picker>,
    running: Option<Running>,
    /// What became of a stopped commit.
    stopped: Option<String>,
}

/// A commit while its hooks run, or the command that writes a message.
struct Running {
    writes: bool,
    stop: Stop,
    said: String,
    scroll: ScrollHandle,
}

/// How long the command for messages may take.
const WRITING: Duration = Duration::from_secs(120);

/// More than this is only in the terminal of who wants to read it all.
const KEPT_OUTPUT: usize = 20_000;

/// Adds what a hook printed. Without colors, and only the last of a long output.
pub(super) fn add_output(said: &mut String, more: &str) {
    said.push_str(more);
    if said.len() > KEPT_OUTPUT * 2 {
        let from = said.ceil_char_boundary(said.len() - KEPT_OUTPUT);
        let from = said[from..].find('\n').map_or(from, |n| from + n + 1);
        said.drain(..from);
    }
}

/// Terminals take codes such as `ESC [ 31 m` for colors. A line that is written again only shows its last text.
pub(super) fn plain(said: &str) -> String {
    let mut out = String::with_capacity(said.len());
    let mut chars = said.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' if chars.next_if_eq(&'[').is_some() => {
                while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
            '\r' if chars.peek().is_some_and(|&c| c != '\n') => {
                out.truncate(out.rfind('\n').map_or(0, |n| n + 1));
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn stopped_text(put_back: &[String]) -> String {
    let mut text = "Stopped. Nothing was committed, and what is staged is as before.".to_owned();
    if !put_back.is_empty() {
        let shown = put_back.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let more = if put_back.len() > 3 { format!(" and {} more", put_back.len() - 3) } else { String::new() };
        text += &format!(
            " Files that changed meanwhile were put back: {shown}{more}. How they were is kept under Stashes."
        );
    }
    text
}

struct Picker {
    filter: Entity<InputState>,
    name: Entity<InputState>,
    email: Entity<InputState>,
    adding: bool,
    error: Option<String>,
    people: Vec<Person>,
}

fn sign_key(path: &Path) -> String {
    format!("commit-sign-off:{}", path.display())
}

/// A changelist isn't tied to a branch, so neither is its message.
fn draft_key(path: &Path, branch: &str, list: Option<&str>) -> String {
    match list {
        Some(list) => format!("commit-draft:{}\n\n{list}", path.display()),
        None => format!("commit-draft:{}\n{branch}", path.display()),
    }
}

fn save_draft(message: &str, template: &str, amend: bool) -> bool {
    !amend && written(message, template)
}

fn written(message: &str, template: &str) -> bool {
    !message.trim().is_empty() && message.trim() != template.trim()
}

impl Form {
    pub(super) fn new(path: &Path, window: &mut Window, cx: &mut Context<LocalPage>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).placeholder("Commit message"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.form.changed(cx);
            }
        })
        .detach();
        cx.on_release(|this, cx| this.form.flush(cx)).detach();
        Self {
            input,
            info: Info::default(),
            pending: None,
            key: None,
            save: None,
            amend: false,
            sign: hub(cx).read(cx).store.setting(&sign_key(path)).ok().flatten().unwrap_or(false),
            authors: vec![],
            picker: None,
            running: None,
            stopped: None,
        }
    }

    fn changed(&mut self, cx: &mut Context<LocalPage>) {
        cx.notify();
        if self.amend || self.key.is_none() {
            return;
        }
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, cx| this.form.flush(cx));
        }));
    }

    fn flush(&mut self, cx: &App) {
        if self.save.take().is_none() || self.amend {
            return;
        }
        let Some(key) = &self.key else { return };
        let message = self.input.read(cx).value().to_string();
        let store = &hub(cx).read(cx).store;
        if save_draft(&message, &self.info.template.text, self.amend) {
            let people = self.authors.iter().map(|p| (p.name.clone(), p.email.clone())).collect();
            let _ = store.set_setting(key, &Draft { message, people });
        } else {
            let _ = store.forget_setting(key);
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<LocalPage>) {
        self.amend = false;
        self.picker = None;
        let draft = self.key.as_ref().and_then(|key| hub(cx).read(cx).store.setting::<Draft>(key).ok().flatten());
        let draft = draft.unwrap_or_else(|| Draft { message: self.info.template.text.clone(), ..Default::default() });
        self.authors = draft.people.into_iter().map(|(name, email)| Person { name, email }).collect();
        self.input.update(cx, |t, cx| t.set_value(draft.message, window, cx));
        cx.notify();
    }
}

fn long_line(message: &str) -> Option<String> {
    message.lines().enumerate().skip(1).find_map(|(i, line)| {
        let n = line.chars().count();
        let trailer = line
            .split_once(':')
            .is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        (n > 72
            && !trailer
            && !line.contains("://")
            && !line.contains("www.")
            && !line.split_whitespace().any(|s| s.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())))
        .then(|| format!("Line {} has {n} characters. 72 fit in most places.", i + 1))
    })
}

fn missing_issue(branch: &str, message: &str) -> Option<u64> {
    let id = git::issue_in_branch(branch)?;
    (!message
        .match_indices(&format!("#{id}"))
        .any(|(i, s)| !message[i + s.len()..].starts_with(|c: char| c.is_ascii_digit())))
    .then_some(id)
}

fn add_issue(message: &str, id: u64) -> String {
    let end = message.find('\n').unwrap_or(message.len());
    format!("{} (#{id}){}", message[..end].trim_end(), &message[end..])
}

/// Whether the person has seen all of `now` already.
fn nothing_new(now: &Result<Findings, String>, seen: &Result<Findings, String>) -> bool {
    match (now, seen) {
        (Ok(now), Ok(seen)) => now.more <= seen.more && now.list.iter().all(|f| seen.list.contains(f)),
        (Err(now), Err(seen)) => now == seen,
        _ => false,
    }
}

const NO_ID: &str = "Git doesn't know your name and email yet.";
fn warning(who: Option<&CommitAs>, counts: impl IntoIterator<Item = Counts>) -> Option<&'static str> {
    let Some(who) = who else { return Some(NO_ID) };
    if who.guessed {
        return Some(ui::mac!("Git made this email up from the name of this Mac."));
    }
    let mut counts = counts.into_iter().peekable();
    (counts.peek().is_some() && counts.all(|c| c == Counts::No))
        .then_some("This email isn't one of your account's, so GitHub won't count the commit for you.")
}

impl LocalPage {
    pub(super) fn sync_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let branch = self.status.as_ref().and_then(|s| s.head.branch.as_deref()).unwrap_or("HEAD");
        let key = draft_key(&self.path, branch, self.target.as_deref());
        let f = &mut self.form;
        let info = f.pending.take();
        if info.is_none() && f.key.as_ref().is_none_or(|k| *k == key) {
            return;
        }
        let switched = f.key.as_ref() != Some(&key);
        let replace = !f.amend
            && info.as_ref().is_some_and(|info| info.template.text != f.info.template.text)
            && !written(&f.input.read(cx).value(), &f.info.template.text);
        if switched || replace {
            f.flush(cx);
        }
        if let Some(info) = info {
            f.info = info;
        }
        if switched || replace {
            f.key = Some(key);
            f.restore(window, cx);
        }
    }

    /// The draft of a changelist goes with its new name, or away with the list.
    pub(super) fn move_list_draft(&mut self, old: &str, new: Option<&str>, cx: &mut Context<Self>) {
        let old = draft_key(&self.path, "", Some(old));
        let new = new.map(|new| draft_key(&self.path, "", Some(new)));
        let f = &mut self.form;
        let open = f.key.as_ref() == Some(&old);
        if open {
            f.flush(cx);
        }
        let store = &hub(cx).read(cx).store;
        if let (Some(new), Ok(Some(draft))) = (&new, store.setting::<Draft>(&old)) {
            let _ = store.set_setting(new, &draft);
        }
        let _ = store.forget_setting(&old);
        if open && new.is_some() {
            f.key = new;
        }
    }

    pub(crate) fn focus_commit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.input.update(cx, |t, cx| t.focus(window, cx));
    }

    fn toggle_amend(&mut self, amend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !amend {
            self.form.restore(window, cx);
            return;
        }
        self.form.flush(cx);
        self.form.amend = true;
        self.form.authors.clear();
        self.form.input.update(cx, |t, cx| t.set_value("", window, cx));
        cx.notify();
        let Some(repo) = self.repo.clone() else { return };
        let key = self.form.key.clone();
        let work = cx.background_spawn(async move { repo.last_message() });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let f = &this.form;
                if f.key == key && f.amend && f.input.read(cx).value().is_empty() {
                    cx.notify();
                    match result {
                        Ok(Some(msg)) => f.input.update(cx, |t, cx| t.set_value(msg.trim_end().to_owned(), window, cx)),
                        Err(err) => this.set_git_error(err, cx),
                        _ => {}
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn do_commit(&mut self, push: bool, without_hooks: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.sync_form(window, cx);
        let f = &mut self.form;
        let message = f.input.read(cx).value().to_string();
        if !written(&message, &f.info.template.text) {
            self.set_plain_error("Write a commit message first.".into(), cx);
            return;
        }
        let Some(who) = &f.info.who else {
            self.set_plain_error(NO_ID.into(), cx);
            return;
        };
        let mut trailers = vec![];
        for line in f.authors.iter().map(Person::co_author).chain(f.sign.then(|| who.person.signed_off())) {
            match line {
                Ok(line) => trailers.push(line),
                Err(e) => {
                    self.set_git_error(e, cx);
                    return;
                }
            }
        }
        let group = self.grouped_files().commit_paths(self.target.as_deref(), self.form.amend);
        let f = &mut self.form;
        f.flush(cx);
        let group = match group {
            Ok(group) => group,
            Err(e) => {
                self.set_plain_error(e.into(), cx);
                return;
            }
        };
        let request = Request {
            group,
            list: self.target.clone(),
            message: git::with_trailers(message.trim(), &trailers),
            amend: f.amend,
            push,
            without_hooks,
            key: f.key.clone(),
        };
        self.forget_applied(&BusyOp::Commit);
        self.busy = Some(BusyOp::Commit);
        self.error = None;
        self.form.stopped = None;
        self.next_list = None;
        cx.notify();
        self.check_commit(request, None, window, cx);
    }

    fn check_commit(
        &mut self,
        request: Request,
        seen: Option<Result<Findings, String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            self.busy = None;
            return;
        };
        let settings = &hub(cx).read(cx).settings.git.checks;
        let checks = Check::ALL.into_iter().filter(|&c| check_info(c, settings).2).collect::<Vec<_>>();
        let branch = self.status.as_ref().and_then(|s| s.head.branch.clone());
        let group = request.group.clone();
        // Checked again after "Commit anyway": the same file may hold something else by now.
        let work = cx.background_spawn(async move {
            match repo.status() {
                Ok(s) if s.head.branch != branch => None,
                Ok(_) => Some(
                    match &group {
                        Some(group) => repo.check_group(&strs(group), &checks),
                        None => repo.check_staged(&checks),
                    }
                    .map_err(|e| e.to_string()),
                ),
                Err(e) => Some(Err(e.to_string())),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(result) = result.filter(|_| this.form.key == request.key) else {
                    this.busy = None;
                    this.set_plain_error("The branch changed. Try again.".into(), cx);
                    this.refresh(cx);
                    return;
                };
                match result {
                    Ok(found) if found.list.is_empty() => this.finish_commit(request, window, cx),
                    result if seen.as_ref().is_some_and(|seen| nothing_new(&result, seen)) => {
                        this.finish_commit(request, window, cx)
                    }
                    result => this.review_commit(request, result, window, cx),
                }
            });
        })
        .detach();
    }

    fn review_commit(
        &self,
        request: Request,
        result: Result<Findings, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let accepted = std::rc::Rc::new(std::cell::Cell::new(false));
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let mut list = vstack(6.).id("commit-findings").max_h(px(330.)).overflow_y_scroll();
            let mut dangerous = false;
            match &result {
                Err(err) => list = list.child(err.clone()),
                Ok(found) => {
                    for (check, items) in groups(found) {
                        let (title, key, on) = check_info(check, &hub(cx).read(cx).settings.git.checks);
                        dangerous |= check == Check::Secrets;
                        let mut heading =
                            hstack(4.).justify_between().child(div().font_weight(FontWeight::SEMIBOLD).child(title));
                        if check != Check::Secrets && on {
                            heading = heading.child(
                                Button::new(("skip-check", check as usize))
                                    .xsmall()
                                    .ghost()
                                    .label("Don't look for this")
                                    .on_click(move |_, _, cx| {
                                        hub(cx).clone().update(cx, |h, cx| h.set(&["git", "checks", key], false, cx));
                                    }),
                            );
                        }
                        list = list.child(heading);
                        if check == Check::BigFiles {
                            list = list.child("GitHub refuses files over 100 MB")
                        }
                        for (i, item) in items {
                            let view = view.clone();
                            let path = item.path.clone();
                            list = list.child(
                                div()
                                    .id(("finding", i))
                                    .cursor_pointer()
                                    .text_color(color(cx.palette().fg_accent))
                                    .child(location(item))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let _ = view.update(cx, |this, cx| {
                                            this.busy = None;
                                            this.set_tab(LocalTab::Changes, window, cx);
                                            this.select_change(path.clone(), true, false, cx);
                                        });
                                    }),
                            );
                        }
                    }
                    if found.more > 0 {
                        list = list.child(format!("and {} more", found.more))
                    }
                }
            }
            let cancel = view.clone();
            let submit = view.clone();
            let request = request.clone();
            let seen = result.clone();
            let done = accepted.clone();
            let ok = accepted.clone();
            dialog
                .title("Look at this before you commit")
                .description(list)
                .show_cancel(true)
                .cancel_text("Cancel")
                .ok_text("Commit anyway")
                .when(dangerous, |d| d.ok_variant(ButtonVariant::Danger))
                .on_close(move |_, _, cx| {
                    if !done.get() {
                        let _ = cancel.update(cx, |this, cx| {
                            this.busy = None;
                            cx.notify()
                        });
                    }
                })
                .on_ok(move |_, window, cx| {
                    if !ok.replace(true) {
                        let _ = submit
                            .update(cx, |this, cx| this.check_commit(request.clone(), Some(seen.clone()), window, cx));
                    }
                    true
                })
        });
    }

    fn finish_commit(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let Request { message, amend, push: also_push, without_hooks, key, group, list } = request;
        let Some(repo) = self.repo.clone() else {
            self.busy = None;
            return;
        };
        let prev_undo = self.last_seen_undo.clone();
        let stop = Stop::default();
        self.form.running =
            Some(Running { writes: false, stop: stop.clone(), said: String::new(), scroll: ScrollHandle::new() });
        let (tx, rx) = async_channel::unbounded::<String>();
        let work = cx.background_spawn(async move {
            let opts = CommitOptions { message, amend, sign: None, all: false };
            let mut hear = |text: &str| {
                let _ = tx.try_send(text.to_owned());
            };
            let done = match &group {
                Some(group) => repo.commit_group(&opts, &strs(group), without_hooks, &stop, &mut hear)?,
                None => repo.commit_watched(&opts, without_hooks, &stop, &mut hear)?,
            };
            let left = list.filter(|_| matches!(done, Committed::Done(_))).and_then(|list| {
                Some((list, repo.status().ok()?.files.into_iter().map(|f| f.path).collect::<Vec<_>>()))
            });
            Ok::<_, git::GitError>((done, left, repo.undo_log().ok().and_then(|v| v.into_iter().last())))
        });
        cx.spawn(async move |this, cx| {
            while let Ok(mut text) = rx.recv().await {
                while let Ok(more) = rx.try_recv() {
                    text.push_str(&more);
                }
                let heard = this.update(cx, |this, cx| {
                    if let Some(running) = &mut this.form.running {
                        add_output(&mut running.said, &text);
                        running.scroll.scroll_to_bottom();
                        cx.notify();
                    }
                });
                if heard.is_err() {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.form.running = None;
                match res {
                    Ok((Committed::Stopped { put_back }, ..)) => {
                        this.form.stopped = Some(stopped_text(&put_back));
                        this.refresh(cx);
                    }
                    Ok((Committed::Done(_), left, new_undo)) => {
                        // What is written for the next commit stays after an amend.
                        if let Some(key) = key.as_ref().filter(|_| !amend) {
                            let _ = hub(cx).read(cx).store.forget_setting(key);
                        }
                        if this.form.key == key {
                            this.form.save = None;
                            this.form.restore(window, cx);
                        }
                        if let Some((list, changed)) = left {
                            this.committed_list(&list, &changed, cx);
                        }
                        if new_undo.is_some() && new_undo != prev_undo {
                            this.undo_banner = new_undo.clone();
                        }
                        this.last_seen_undo = new_undo;
                        this.refresh(cx);
                        // On its own, so that a refused push doesn't look like a failed commit.
                        if also_push {
                            this.do_push(false, cx);
                        }
                    }
                    Err(err) => {
                        this.set_git_error(err, cx);
                        this.refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs the user's own command, which gets the diff of what would be committed.
    fn write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = hub(cx).read(cx).settings.git.message_command.clone();
        if self.busy.is_some() || command.trim().is_empty() {
            return;
        }
        self.sync_form(window, cx);
        let group = match self.grouped_files().commit_paths(self.target.as_deref(), false) {
            Ok(group) => group,
            Err(e) => return self.set_plain_error(e.into(), cx),
        };
        let Some(repo) = self.repo.clone() else { return };
        let key = self.form.key.clone();
        let stop = Stop::default();
        self.busy = Some(BusyOp::Message);
        self.error = None;
        self.form.stopped = None;
        self.form.running =
            Some(Running { writes: true, stop: stop.clone(), said: String::new(), scroll: ScrollHandle::new() });
        cx.notify();
        let work = cx.background_spawn(async move {
            let group = group.as_ref().map(|g| strs(g));
            repo.message_from(&command, group.as_deref(), &stop, WRITING)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.form.running = None;
                match res {
                    Ok(Some(message)) if this.form.key == key => this.use_message(message, window, cx),
                    Ok(Some(_)) => this.set_plain_error("The branch changed, so the message wasn't used.".into(), cx),
                    Ok(None) => {}
                    Err(e) => this.set_git_error(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_message(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.form.input.read(cx).value();
        if current == message {
            return;
        }
        if !written(&current, &self.form.info.template.text) {
            self.replace_message(message, window, cx);
            return;
        }
        let key = self.form.key.clone();
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let message = message.clone();
            let key = key.clone();
            dialog.title("Replace the commit message?").show_cancel(true).ok_text("Replace").on_ok(
                move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.form.key == key && this.busy.is_none() {
                            this.replace_message(message.clone(), window, cx);
                        }
                    });
                    true
                },
            )
        });
    }

    fn replace_message(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        self.form.input.update(cx, |t, cx| t.replace_all(message, window, cx));
        self.form.changed(cx);
    }

    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.form.picker.take().is_some() {
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name or email"));
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        self.form.picker = Some(Picker {
            filter,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Name")),
            email: cx.new(|cx| InputState::new(window, cx).placeholder("Email")),
            error: None,
            adding: false,
            people: vec![],
        });
        let work = cx.background_spawn(async move { repo.people() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(picker) = &mut this.form.picker {
                    match result {
                        Ok(people) => picker.people = people,
                        Err(e) => picker.error = Some(e.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choose(&mut self, person: Person, cx: &mut Context<Self>) {
        let f = &mut self.form;
        if let Some(i) = f.authors.iter().position(|p| p == &person) {
            f.authors.remove(i);
        } else if let Err(e) = person.co_author() {
            if let Some(p) = &mut f.picker {
                p.error = Some(e.to_string());
            }
        } else {
            f.authors.push(person);
        }
        f.changed(cx);
    }

    fn render_picker(&self, picker: &Picker, cx: &mut Context<Self>) -> Div {
        let query = picker.filter.read(cx).value().to_lowercase();
        let mut list = vstack(2.).id("author-list").max_h(px(110.)).overflow_y_scroll();
        for (i, person) in picker.people.iter().enumerate() {
            let label = format!("{} <{}>", person.name, person.email);
            if !label.to_lowercase().contains(&query) {
                continue;
            }
            let checked = self.form.authors.contains(person);
            let person = person.clone();
            list = list.child(
                Button::new(("author", i))
                    .xsmall()
                    .ghost()
                    .when(checked, |b| b.icon(Octicon::Check))
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(person.clone(), cx))),
            );
        }
        vstack(4.)
            .child(Input::new(&picker.filter))
            .child(list)
            .child(Button::new("new-author").xsmall().label("Add somebody else…").on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(p) = &mut this.form.picker {
                        p.adding = !p.adding;
                        cx.notify()
                    }
                },
            )))
            .when(picker.adding, |d| {
                d.child(Input::new(&picker.name)).child(Input::new(&picker.email)).child(
                    Button::new("add-author").small().label("Add").on_click(cx.listener(|this, _, _, cx| {
                        let Some(p) = &mut this.form.picker else { return };
                        let person = Person {
                            name: p.name.read(cx).value().trim().to_owned(),
                            email: p.email.read(cx).value().trim().to_owned(),
                        };
                        if let Err(e) = person.co_author() {
                            p.error = Some(e.to_string());
                            cx.notify();
                            return;
                        }
                        p.error = None;
                        p.adding = false;
                        if !this.form.authors.contains(&person) {
                            this.choose(person, cx);
                        }
                        cx.notify();
                    })),
                )
            })
            .children(picker.error.clone().map(|e| div().text_color(color(cx.palette().fg_danger)).child(e)))
    }

    /// Takes the place of the buttons while a commit runs.
    fn render_running(&self, cx: &mut Context<Self>) -> Option<Div> {
        let running = self.form.running.as_ref()?;
        let p = cx.palette();
        let said = plain(&running.said);
        let asked = running.stop.is_asked();
        Some(
            vstack(8.)
                .flex_none()
                .px(px(12.))
                .py(px(8.))
                .when(!said.trim().is_empty(), |d| {
                    d.child(
                        div()
                            .id("hook-output")
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .track_scroll(&running.scroll)
                            .p(px(8.))
                            .rounded(px(6.))
                            .bg(color(p.bg_inset))
                            .font_family(cx.look().code_font.clone())
                            .text_size(px(11.))
                            .child(said.trim_end().to_owned()),
                    )
                })
                .child(
                    hstack(8.)
                        .child(div().flex_1().text_color(color(p.fg_muted)).child(if asked {
                            "Stopping…"
                        } else if running.writes {
                            "Writing a message…"
                        } else if self.form.info.hooks {
                            "Committing. Hooks run."
                        } else {
                            "Committing…"
                        }))
                        .child(Button::new("commit-stop").small().label("Stop").disabled(asked).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(running) = &this.form.running {
                                    running.stop.stop();
                                    cx.notify();
                                }
                            },
                        ))),
                ),
        )
    }

    pub(super) fn render_commit_form(&self, grouped: &GroupedFiles, cx: &mut Context<Self>) -> AnyElement {
        let f = &self.form;
        let p = cx.palette();
        let busy = self.busy.is_some();
        let msg = f.input.read(cx).value();
        let subj_len = msg.lines().next().unwrap_or_default().chars().count();
        let can_commit = !busy
            && f.info.who.is_some()
            && written(&msg, &f.info.template.text)
            && grouped.commit_paths(self.target.as_deref(), f.amend).is_ok();
        let issue =
            self.status.as_ref().and_then(|s| s.head.branch.as_deref()).and_then(|branch| missing_issue(branch, &msg));
        let view = cx.weak_entity();
        let history = Button::new("recent-messages")
            .xsmall()
            .label("Last messages")
            .disabled(busy || f.info.messages.is_empty())
            .dropdown_menu(move |mut menu, _, cx| {
                if let Some(page) = view.upgrade() {
                    for text in &page.read(cx).form.info.messages {
                        let message = text.clone();
                        let view = view.clone();
                        menu = menu.item(menu_item(text.lines().next().unwrap_or_default().to_owned(), None).on_click(
                            move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| this.use_message(message.clone(), window, cx));
                            },
                        ));
                    }
                }
                menu
            });
        let tools = hstack(4.)
            .flex_wrap()
            .child(history)
            .when(!f.amend && !hub(cx).read(cx).settings.git.message_command.trim().is_empty(), |d| {
                d.child(
                    Button::new("write-message")
                        .xsmall()
                        .label("Write a message")
                        .tooltip("Gives the staged diff to the command from the settings")
                        .disabled(
                            busy || f.key.is_none() || grouped.commit_paths(self.target.as_deref(), false).is_err(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.write_message(window, cx))),
                )
            })
            .child(
                Button::new("authors")
                    .xsmall()
                    .label("Co-authors")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_picker(window, cx))),
            )
            .children(issue.map(|id| {
                Button::new("add-issue").xsmall().label(format!("Add #{id}")).disabled(busy).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let message = add_issue(&this.form.input.read(cx).value(), id);
                        this.replace_message(message, window, cx);
                    },
                ))
            }));
        let who = f.info.who.as_ref();
        let h = hub(cx).read(cx);
        let warn = warning(
            who,
            h.accounts.iter().map(|a| {
                let profile = h.saved::<github::profile::ProfileAnswer>(a.id, &sync::profile::profile(&a.login));
                let public = profile.as_ref().and_then(|p| p.repository_owner.as_ref()?.email.as_deref());
                git::email_counts(&who.unwrap().person.email, &a.login, a.id, public)
            }),
        );
        let muted = |line: String| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(line);
        let mut body = vstack(6.)
            .flex_none()
            .w_full()
            .px(px(12.))
            .py(px(10.))
            .text_size(px(12.))
            .children(self.render_target(grouped, cx))
            .child(
                hstack(6.)
                    .justify_between()
                    .child(muted(format!(
                        "Commit message ({})",
                        crate::shortcut_rules::format_chord(crate::shortcut_rules::for_this_system("cmd-enter"))
                    )))
                    .when(subj_len > 0, |d| {
                        d.child(
                            div()
                                .text_color(color(if subj_len > 72 {
                                    p.fg_danger
                                } else if subj_len > 50 {
                                    p.fg_attention
                                } else {
                                    p.fg_muted
                                }))
                                .child(format!("{subj_len}/50")),
                        )
                    }),
            )
            .child(Textarea::new(&f.input).disabled(busy || f.key.is_none()))
            .children(long_line(&msg).map(muted))
            .children(f.stopped.clone().map(muted))
            .when(f.info.unreadable, |d| d.child(muted("Couldn't read the commit template.".into())))
            .children(f.info.template.hints.iter().cloned().map(muted))
            .child(tools);
        if let Some(picker) = &f.picker
            && !busy
        {
            body = body.child(self.render_picker(picker, cx));
        }
        if !f.authors.is_empty() {
            body = body.child(hstack(4.).flex_wrap().children(f.authors.iter().cloned().enumerate().map(|(i, a)| {
                Button::new(("remove-author", i))
                    .xsmall()
                    .label(format!("{} ×", a.name))
                    .tooltip(a.email.clone())
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(a.clone(), cx)))
            })));
        }
        if let Some(who) = who {
            let signed = f.info.signed.map(|with| format!(", signed with {}", with.name())).unwrap_or_default();
            body = body.child(muted(format!("As {} <{}>{signed}", who.person.name, who.person.email)))
        }
        if let Some(warn) = warn {
            body = body.child(
                vstack(2.).items_start().text_color(color(p.fg_attention)).child(warn).child(
                    Button::new("change-author")
                        .ghost()
                        .xsmall()
                        .label("Change")
                        .on_click(cx.listener(|this, _, window, cx| this.set_tab(LocalTab::Here, window, cx))),
                ),
            );
        }
        let at_once = self.resolution.is_none() && hub(cx).read(cx).settings.git.push_after_commit;
        let listed = self.target.is_some();
        // Outside of the part that scrolls, so that it can always be reached.
        let buttons = vstack(8.)
            .flex_none()
            .px(px(12.))
            .pb(px(12.))
            .pt(px(8.))
            .child(
                hstack(6.)
                    .child(
                        Switch::new("commit-amend")
                            .checked(f.amend)
                            .disabled(busy)
                            .on_click(cx.listener(|this, on: &bool, window, cx| this.toggle_amend(*on, window, cx))),
                    )
                    .child("Amend")
                    .child(Switch::new("commit-sign").checked(f.sign).disabled(busy).on_click(cx.listener(
                        |this, on: &bool, _, cx| {
                            this.form.sign = *on;
                            let _ = hub(cx).read(cx).store.set_setting(&sign_key(&this.path), on);
                            cx.notify();
                        },
                    )))
                    .child("Sign off"),
            )
            .child(
                hstack(6.)
                    .child(
                        Button::new("commit-btn")
                            .small()
                            .primary()
                            .label(match (f.amend, at_once) {
                                (false, false) if listed => "Commit list",
                                (false, true) if listed => "Commit list & push",
                                (false, false) => "Commit",
                                (false, true) => "Commit & push",
                                (true, false) => "Amend",
                                (true, true) => "Amend & push",
                            })
                            .loading(self.busy == Some(BusyOp::Commit))
                            .disabled(!can_commit)
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.do_commit(at_once, false, window, cx)),
                            ),
                    )
                    .when(self.resolution.is_none(), |d| {
                        d.child(
                            Button::new("commit-push-btn")
                                .small()
                                .label(match (f.amend, at_once) {
                                    (false, false) if listed => "Commit list & push",
                                    (false, false) => "Commit & push",
                                    (false, true) => "Only commit",
                                    (true, false) => "Amend & push",
                                    (true, true) => "Only amend",
                                })
                                .disabled(!can_commit)
                                .on_click(
                                    cx.listener(move |this, _, window, cx| this.do_commit(!at_once, false, window, cx)),
                                ),
                        )
                    })
                    .when(f.info.hooks, |d| {
                        d.child(
                            Button::new("commit-without-hooks")
                                .small()
                                .ghost()
                                .label("Without hooks")
                                .tooltip("Commits this once without running the hooks of this clone")
                                .disabled(!can_commit)
                                .on_click(
                                    cx.listener(move |this, _, window, cx| this.do_commit(at_once, true, window, cx)),
                                ),
                        )
                    }),
            );
        vstack(0.)
            .max_h(relative(0.5))
            .border_t_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(div().id("commit-form").min_h_0().overflow_y_scroll().child(body))
            .child(self.render_running(cx).unwrap_or(buttons))
            .into_any_element()
    }
}

#[derive(Clone)]
struct Request {
    message: String,
    amend: bool,
    push: bool,
    without_hooks: bool,
    key: Option<String>,
    /// Only these files, instead of everything that is staged.
    group: Option<Vec<String>>,
    /// The changelist they are from.
    list: Option<String>,
}

pub(super) fn strs(paths: &[String]) -> Vec<&str> {
    paths.iter().map(String::as_str).collect()
}

fn check_info(check: Check, s: &settings::Checks) -> (&'static str, &'static str, bool) {
    match check {
        Check::ConflictMarks => ("Conflict marks", "conflict_marks", s.conflict_marks),
        Check::Secrets => ("Secrets", "secrets", s.secrets),
        Check::SecretFiles => ("Files that usually hold secrets", "secret_files", s.secret_files),
        Check::BigFiles => ("Files over 50 MB", "big_files", s.big_files),
        Check::LineEnds => ("Line ends that differ from the file", "line_ends", s.line_ends),
        Check::Todo => ("TODO in new lines", "todo", s.todo),
    }
}

fn groups(found: &Findings) -> Vec<(Check, Vec<(usize, &Finding)>)> {
    Check::ALL
        .into_iter()
        .filter_map(|check| {
            let items: Vec<_> = found.list.iter().enumerate().filter(|(_, f)| f.check == check).collect();
            (!items.is_empty()).then_some((check, items))
        })
        .collect()
}

fn location(f: &Finding) -> String {
    let mut text = f.path.clone();
    if let Some(n) = f.line {
        text.push_str(&format!(":{n}"))
    }
    if let Some(kind) = f.kind {
        text.push_str(&format!(" · {kind}"))
    }
    if let Some(size) = f.size {
        text.push_str(&format!(" · {:.1} MB", size as f64 / 1048576.))
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn output_is_plain_and_keeps_its_end() {
        assert_eq!(plain("\u{1b}[31mred\u{1b}[0m\n10%\r90%\r\ndone\u{7}"), "red\n90%\ndone");
        let mut said = "é\n".repeat(KEPT_OUTPUT);
        add_output(&mut said, "last");
        assert!(said.len() <= KEPT_OUTPUT + 4 && said.starts_with('é') && said.ends_with("last"));
    }

    #[test]
    fn a_stopped_commit_names_what_was_put_back() {
        assert!(!stopped_text(&[]).contains("put back"));
        let files = ["a", "b", "c", "d"].map(str::to_owned);
        assert!(stopped_text(&files).contains("a, b, c and 1 more."));
    }

    #[test]
    fn only_the_first_long_body_line_counts() {
        let long = "é".repeat(90);
        let message = format!("{long}\nSee https://example.org/{long}\nCo-authored-by: {long}\n{long}\n{long}");
        assert_eq!(long_line(&message).as_deref(), Some("Line 4 has 90 characters. 72 fit in most places."));
        assert_eq!(long_line(&format!("title\n{}\n{long}@example.org", "é".repeat(72))), None);
    }

    #[test]
    fn the_issue_goes_after_the_subject_once() {
        let branch = "fix/123-login";
        assert_eq!(missing_issue(branch, "Fix #1234"), Some(123));
        let message = add_issue("Fix login\n\nKeep this.", 123);
        assert_eq!(message, "Fix login (#123)\n\nKeep this.");
        assert_eq!(missing_issue(branch, &message), None);
        assert_eq!(missing_issue(branch, "Fix login\nSee #123."), None);
    }

    #[test]
    fn only_written_messages_make_drafts() {
        assert!(!written("  ", "Title"));
        assert!(!written("Title\n", "Title"));
        assert!(save_draft("Title\nBody", "Title", false));
        assert!(!save_draft("Title\nBody", "Title", true));
    }

    #[test]
    fn a_kind_has_one_heading_and_locations_keep_their_order() {
        let item =
            Finding { check: Check::Secrets, path: "notes".into(), line: Some(4), kind: Some("Example"), size: None };
        let found = Findings {
            list: vec![item.clone(), Finding { check: Check::Todo, kind: None, ..item.clone() }, item],
            more: 3,
        };
        let grouped = groups(&found);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0, Check::Secrets);
        assert_eq!(grouped[0].1[1].0, 2);
        assert_eq!(location(grouped[0].1[0].1), "notes:4 · Example");
        assert_eq!(location(grouped[1].1[0].1), "notes:4");
    }

    #[test]
    fn only_a_definite_no_for_every_account_warns() {
        let mut who =
            CommitAs { person: Person { name: "Sam".into(), email: "sam@example.org".into() }, guessed: false };
        assert_eq!(warning(None, []), Some(NO_ID));
        assert_eq!(warning(Some(&who), []), None);
        for c in [Counts::Yes, Counts::Unknown] {
            assert_eq!(warning(Some(&who), [Counts::No, c]), None);
        }
        assert_eq!(
            warning(Some(&who), [Counts::No, Counts::No]),
            Some("This email isn't one of your account's, so GitHub won't count the commit for you.")
        );
        who.guessed = true;
        assert_eq!(
            warning(Some(&who), [Counts::Yes]),
            Some(ui::mac!("Git made this email up from the name of this Mac."))
        );
    }

    #[test]
    fn only_what_was_seen_may_go_on() {
        let one =
            |line| git::Finding { check: Check::Secrets, path: "a".into(), line: Some(line), kind: None, size: None };
        let found = |lines: &[usize], more| Ok(Findings { list: lines.iter().map(|l| one(*l)).collect(), more });
        assert!(nothing_new(&found(&[1], 0), &found(&[1, 2], 0)));
        assert!(!nothing_new(&found(&[1, 3], 0), &found(&[1, 2], 0)));
        assert!(!nothing_new(&found(&[1], 1), &found(&[1], 0)));
        assert!(!nothing_new(&found(&[1], 0), &Err("no".into())));
        assert!(!nothing_new(&Err("other".into()), &Err("no".into())));
    }
}
