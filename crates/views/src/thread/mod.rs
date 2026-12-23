//! A pull request or an issue.

mod checks;
mod commits;
mod draw;
mod files;
mod merge;
mod model;

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use github::models::User;
use gpui_kit::{prelude::*, *};
use store::{Change, ItemState, OutboxEntry};
use sync::{Action, Edit, Priority, Remark, Want, wants};
use ui::{ActiveLook, InputEvent, InputState, Octicon, TextareaState};

use crate::{Page, Route, SettingsChanged, content::Fold, hub};
use files::{Files, Lines};
use model::{Entry, Model, Post, Subject};

gpui_kit::actions!(thread, [Refresh, NextTab, PreviousTab, Comment, Send, NextFile, PreviousFile, ToggleViewed, Leave]);

pub fn bind_keys(cx: &mut App) {
    let page = Some("Thread");
    let reading = Some("Thread && !Input");
    cx.bind_keys([
        KeyBinding::new("cmd-r", Refresh, page),
        KeyBinding::new("]", NextTab, reading),
        KeyBinding::new("[", PreviousTab, reading),
        KeyBinding::new("r", Comment, reading),
        KeyBinding::new("j", NextFile, reading),
        KeyBinding::new("k", PreviousFile, reading),
        KeyBinding::new("v", ToggleViewed, reading),
        KeyBinding::new("cmd-enter", Send, page),
        KeyBinding::new("escape", Leave, Some("Thread > Input")),
    ]);
}

/// Saved answers younger than this are shown without asking again.
const FRESH: u64 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Conversation,
    Commits,
    Checks,
    Files,
}

/// A post in the conversation, or in a thread about lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Entry(usize),
    Reply(usize, usize),
}

/// One row of the conversation. Long comments are split into their blocks, so that
/// drawing never has to lay out more than what is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Head(At),
    Block(At, usize),
    /// The whole post as a text field.
    Editor(At),
    Foot(At),
    Note(usize),
    Commit(usize),
    ThreadHead(usize),
    Hunk(usize),
    ThreadFoot(usize),
    Merge,
    Composer,
}

/// Where something is being typed.
struct Writing {
    on: Target,
    text: Entity<TextareaState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// A thread, by its first comment.
    Reply(u64),
    Edit(Remark),
    /// Lines of the diff.
    Lines(Lines),
}

struct MergeForm {
    method: String,
    title: Entity<InputState>,
    message: Entity<TextareaState>,
}

pub struct ThreadPage {
    subject: Subject,
    model: Arc<Model>,
    /// Saved answers this page is drawn from.
    keys: HashSet<String>,
    /// The commit whose checks were asked for.
    checked: String,
    rows: Vec<Row>,
    list: ListState,
    tab: Tab,
    folds: HashSet<Fold>,
    /// Resolved threads the user opened, by their first comment.
    unfolded: HashSet<u64>,
    checks_shown: bool,
    composer: Entity<TextareaState>,
    writing: Option<Writing>,
    new_title: Option<Entity<InputState>>,
    merge_form: Option<MergeForm>,
    /// Chosen in the menu next to the merge button.
    merge_method: Option<String>,
    files: Option<Files>,
    focus: FocusHandle,
    /// When this was last on screen.
    seen: Instant,
    reload: Option<Task<()>>,
    reload_again: bool,
    save_draft: Option<Task<()>>,
}

impl ThreadPage {
    pub fn new(
        account: u64,
        repo: String,
        number: u64,
        is_pull: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subject = Subject { account, repo, number, is_pull };
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.subject.account && this.keys.contains(key) => {
                if this.is_files_key(key) {
                    this.load_files(cx);
                } else {
                    this.reload(cx);
                }
            }
            Change::Outbox(account) if *account == this.subject.account => this.reload(cx),
            Change::Image(_) => {
                this.list.remeasure();
                cx.notify();
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        let draft: String = hub.read(cx).store.setting(&draft_key(&subject)).ok().flatten().unwrap_or_default();
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(4, 16).placeholder("Add a comment").default_value(draft)
        });
        cx.subscribe(&composer, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.keep_draft(cx);
                cx.notify();
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let alive = this.update(cx, |this, cx| {
                    // The window redraws every minute, so this is a page someone can see.
                    if this.seen.elapsed() < Duration::from_secs(70) {
                        this.ask(FRESH, cx);
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        })
        .detach();
        let mut this = Self {
            subject,
            model: Arc::default(),
            keys: HashSet::new(),
            checked: String::new(),
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            tab: Tab::Conversation,
            folds: HashSet::new(),
            unfolded: HashSet::new(),
            checks_shown: false,
            composer,
            writing: None,
            new_title: None,
            merge_form: None,
            merge_method: None,
            files: None,
            focus: cx.focus_handle(),
            seen: Instant::now(),
            reload: None,
            reload_again: false,
            save_draft: None,
        };
        // Saved answers show in the first frame. Later changes load in the background.
        let model = Model::load(&hub.read(cx).store, &this.subject, &this.me(cx), None);
        this.set_model(model, cx);
        this.ask(FRESH, cx);
        this
    }

    /// Opens on a certain tab, for links to `/files` and such.
    pub fn show_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(Tab::Files, window, cx);
    }

    fn me(&self, cx: &App) -> User {
        let account = hub(cx).read(cx).account(self.subject.account).cloned();
        account
            .map(|a| User { id: a.id, login: a.login, avatar_url: a.avatar_url, ..Default::default() })
            .unwrap_or_default()
    }

    // Loading

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.subject.account, want, Priority::Now, max_age);
    }

    /// Asks for everything the page shows that is older than `max_age` seconds.
    fn ask(&mut self, max_age: u64, cx: &App) {
        let Subject { repo, number, is_pull, .. } = self.subject.clone();
        // The one asked for last is fetched first.
        self.want(wants::issue(&repo, number), max_age, cx);
        if is_pull {
            if self.files.is_some() {
                self.want(wants::files(&repo, number), max_age, cx);
            }
            if self.tab == Tab::Commits {
                self.want(wants::commits(&repo, number), max_age, cx);
            }
            self.ask_checks(max_age, cx);
            self.want(wants::review_comments(&repo, number), max_age, cx);
            self.want(wants::pull_extra(&repo, number), max_age, cx);
        }
        self.want(wants::timeline(&repo, number), max_age, cx);
        if is_pull {
            self.want(wants::pull(&repo, number), max_age, cx);
        }
    }

    fn ask_checks(&mut self, max_age: u64, cx: &App) {
        let sha = self.model.sha().to_string();
        if !sha.is_empty() {
            self.want(wants::statuses(&self.subject.repo, &sha), max_age, cx);
            self.want(wants::check_runs(&self.subject.repo, &sha), max_age, cx);
        }
        self.checked = sha;
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reload.is_some() {
            self.reload_again = true;
            return;
        }
        let (store, subject) = (hub(cx).read(cx).store.clone(), self.subject.clone());
        let (me, old) = (self.me(cx), self.model.clone());
        let load = cx.background_spawn(async move { Model::load(&store, &subject, &me, Some(&old)) });
        self.reload = Some(cx.spawn(async move |this, cx| {
            let model = load.await;
            let _ = this.update(cx, |this, cx| {
                this.reload = None;
                this.set_model(model, cx);
                if std::mem::take(&mut this.reload_again) {
                    this.reload(cx);
                }
            });
        }));
    }

    fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        // Links often call a pull request an issue, or the other way around.
        let is_pull = model.issue.as_ref().map(|i| i.is_pull_request());
        if is_pull.is_some_and(|is_pull| is_pull != self.subject.is_pull) {
            self.subject.is_pull = !self.subject.is_pull;
            self.tab = Tab::Conversation;
            self.ask(FRESH, cx);
            self.reload(cx);
            return;
        }
        self.model = Arc::new(model);
        if self.checked != self.model.sha() {
            self.ask_checks(FRESH, cx);
        }
        self.arrange(cx);
    }

    /// Works out the rows, keeping the place the reader is at.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = vec![];
        for (i, entry) in self.model.entries.iter().enumerate() {
            match entry {
                Entry::Post(post) => rows.extend(self.post_rows(At::Entry(i), post)),
                Entry::Note(_) => rows.push(Row::Note(i)),
                Entry::Commit { .. } => rows.push(Row::Commit(i)),
                Entry::Thread(t) => rows.extend(self.thread_rows(*t, true)),
            }
        }
        if !rows.is_empty() {
            if self.subject.is_pull && self.model.pull.is_some() {
                rows.push(Row::Merge);
            }
            rows.push(Row::Composer);
        }
        let same = self.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let max = self.rows.len().min(rows.len()) - same;
        let tail = self.rows.iter().rev().zip(rows.iter().rev()).take(max).take_while(|(a, b)| a == b).count();
        self.list.splice(same..self.rows.len() - tail, rows.len() - tail - same);
        self.list.remeasure();
        self.rows = rows;
        self.arrange_files(cx);
        cx.notify();
    }

    fn post_rows(&self, at: At, post: &Post) -> Vec<Row> {
        if matches!(&self.writing, Some(Writing { on: Target::Edit(on), .. }) if post.on == Some(*on)) {
            return vec![Row::Head(at), Row::Editor(at)];
        }
        let blocks = (0..post.blocks.len()).map(|b| Row::Block(at, b));
        std::iter::once(Row::Head(at)).chain(blocks).chain([Row::Foot(at)]).collect()
    }

    // Doing things

    fn act(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let action = Action::edit(&self.subject.repo, self.subject.number, edit);
        let _ = hub(cx).read(cx).engine.act(self.subject.account, action);
    }

    fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == Tab::Files {
            self.open_files(cx);
        }
        self.ask(FRESH, cx);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn cycle(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.subject.is_pull {
            return;
        }
        let tabs = [Tab::Conversation, Tab::Commits, Tab::Checks, Tab::Files];
        let at = tabs.iter().position(|t| *t == self.tab).unwrap_or(0);
        self.set_tab(tabs[(at + if forward { 1 } else { 3 }) % 4], window, cx);
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        self.save_draft = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, cx| {
                let text = this.composer.read(cx).value().to_string();
                let _ = hub(cx).read(cx).store.set_setting(&draft_key(&this.subject), &text);
            });
        }));
    }

    /// Sends what is in the comment field, then closes or reopens if asked to.
    fn comment(&mut self, state: Option<Edit>, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.composer.read(cx).value().trim().to_string();
        if !body.is_empty() {
            self.act(Edit::Comment { body }, cx);
            self.composer.update(cx, |text, cx| text.set_value("", window, cx));
            self.keep_draft(cx);
        }
        if let Some(state) = state {
            self.act(state, cx);
        }
    }

    /// Starts a comment, with something quoted if there is something to quote.
    fn quote(&mut self, quote: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(Tab::Conversation, window, cx);
        self.composer.update(cx, |text, cx| {
            if !quote.is_empty() {
                let before = text.value().trim_end().to_string();
                let gap = if before.is_empty() { "" } else { "\n\n" };
                text.set_value(format!("{before}{gap}{quote}"), window, cx);
            }
            text.focus(window, cx);
        });
        self.list.scroll_to_end();
        cx.notify();
    }

    fn write(&mut self, on: Target, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let hint = match on {
            Target::Reply(_) => "Reply",
            Target::Edit(_) => "Edit comment",
            Target::Lines(_) => "Comment on this code",
        };
        let text = text.to_string();
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 20).placeholder(hint).default_value(text));
        text.update(cx, |text, cx| text.focus(window, cx));
        cx.observe(&text, |this, _, cx| {
            // The field grows with its text.
            this.list.remeasure();
            this.remeasure_files();
            cx.notify();
        })
        .detach();
        self.writing = Some(Writing { on, text });
        self.arrange(cx);
    }

    fn finish_writing(&mut self, send: bool, window: &mut Window, cx: &mut Context<Self>) {
        if send && matches!(self.writing, Some(Writing { on: Target::Lines(_), .. })) {
            self.finish_line_comment(false, window, cx);
            return;
        }
        let Some(writing) = self.writing.take() else { return };
        let body = writing.text.read(cx).value().trim().to_string();
        if send && !body.is_empty() {
            let edit = match writing.on {
                Target::Reply(to) => Edit::Reply { to, body },
                Target::Edit(on) => Edit::ChangeComment { on, body },
                Target::Lines(_) => return,
            };
            self.act(edit, cx);
        }
        self.focus.clone().focus(window, cx);
        self.arrange(cx);
    }

    /// Cmd-Enter sends whatever is being typed.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing.as_ref().is_some_and(|w| w.text.focus_handle(cx).is_focused(window)) {
            self.finish_writing(true, window, cx);
        } else if self.composer.focus_handle(cx).is_focused(window) {
            self.comment(None, window, cx);
        } else if self.is_reviewing(window, cx) {
            self.submit_review(window, cx);
        }
    }

    fn start_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.model.title().to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.finish_title(true, window, cx);
            }
        })
        .detach();
        self.new_title = Some(input);
        cx.notify();
    }

    fn finish_title(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.new_title.take() else { return };
        let title = input.read(cx).value().trim().to_string();
        if save && !title.is_empty() && title != self.model.title() {
            self.act(Edit::Title { title }, cx);
        }
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn retry(&mut self, entry: &OutboxEntry, cx: &mut Context<Self>) {
        let _ = hub(cx).read(cx).engine.retry(entry);
    }

    fn discard(&mut self, entry: &OutboxEntry, cx: &mut Context<Self>) {
        let _ = hub(cx).read(cx).engine.discard(entry);
    }

    fn can_write(&self) -> bool {
        self.model.extra.can_write()
    }

    /// Whether the signed-in person can change the title, or close this.
    fn can_change(&self, cx: &App) -> bool {
        let mine = self.model.author().is_some_and(|a| a.id == self.subject.account);
        mine || self.can_write() || hub(cx).read(cx).account(self.subject.account).is_none()
    }
}

fn draft_key(subject: &Subject) -> String {
    format!("draft:{}:{}#{}", subject.account, subject.repo, subject.number)
}

impl Focusable for ThreadPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ThreadPage {
    fn route(&self) -> Option<Route> {
        let Subject { repo, number, is_pull, .. } = self.subject.clone();
        Some(if is_pull { Route::Pull { repo, number } } else { Route::Issue { repo, number } })
    }

    fn title(&self, _: &App) -> SharedString {
        match self.model.title() {
            "" => format!("{} #{}", self.subject.repo, self.subject.number).into(),
            title => format!("{title} #{}", self.subject.number).into(),
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        self.subject.repo.replace('/', " / ").into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        state_icon(self.subject.is_pull, self.model.state(), cx.palette())
    }
}

/// How an issue or pull request looks in lists and on tabs.
pub fn state_icon(is_pull: bool, state: ItemState, p: &ui::Palette) -> (Octicon, u32) {
    match (is_pull, state) {
        (true, ItemState::Merged) => (Octicon::GitMerge, p.fg_done),
        (true, ItemState::Closed) => (Octicon::GitPullRequestClosed, p.fg_closed),
        (true, ItemState::Draft) => (Octicon::GitPullRequestDraft, p.fg_muted),
        (true, ItemState::Unknown) => (Octicon::GitPullRequest, p.fg_muted),
        (true, _) => (Octicon::GitPullRequest, p.fg_open),
        (false, ItemState::Closed) => (Octicon::IssueClosed, p.fg_done),
        (false, ItemState::NotPlanned) => (Octicon::Skip, p.fg_muted),
        (false, ItemState::Unknown) => (Octicon::IssueOpened, p.fg_muted),
        (false, _) => (Octicon::IssueOpened, p.fg_open),
    }
}
