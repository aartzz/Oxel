//! The review being written: comments that only the user sees until it is submitted, here or on github.com.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use github::graph::{PendingComment, PullExtraAnswer};
use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState, Store};
use sync::{
    Action, Edit, LineComment, Remark,
    reviews::{self, MOVED, NO_LINE, PendingChange, PendingOn},
    wants,
};
use ui::{ActiveLook, Button, ButtonVariants, WindowExt, color};

use super::{
    At, Row, Subject, Target, ThreadPage, Writing,
    draw::GUTTER,
    model::{LineThread, Model, Post},
};
use crate::{
    avatar,
    bits::{hstack, login, strong, tag, vstack},
    hub,
};

/// A comment of the review that isn't submitted yet.
pub struct Pending {
    /// GitHub's id, or Oxel's own until GitHub gives one.
    pub id: String,
    pub post: Post,
    pub path: String,
    /// In the newest commit. `None` once the line is gone.
    pub line: Option<u32>,
    pub old_side: bool,
    /// Where it was written.
    pub commit: String,
    pub first_line: Option<u32>,
    /// The first of several lines.
    pub start: Option<u32>,
    /// About the file instead of its lines.
    pub whole: bool,
    /// The first comment of the thread that this answers.
    pub reply_to: Option<u64>,
    /// REST's id, by which it goes on once it is submitted.
    pub number: Option<u64>,
}

impl Pending {
    pub fn is_refused(&self) -> bool {
        self.post.waiting.as_ref().is_some_and(|e| e.state == OutboxState::Failed)
    }

    /// Where it stands, for people.
    fn place(&self) -> String {
        match self.line.or(self.first_line).filter(|_| !self.whole) {
            Some(line) => match self.start.filter(|start| *start < line) {
                Some(start) => format!("{}:{start}-{line}", self.path),
                None => format!("{}:{line}", self.path),
            },
            None => self.path.clone(),
        }
    }
}

/// Stays the same when GitHub names the comment, or an open field would close.
fn key_of(name: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    4 << 60 | hasher.finish() >> 4
}

fn new_name() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("local:{now:x}-{}", LAST.fetch_add(1, Ordering::Relaxed))
}

/// An `Add` in the outbox, as GitHub would answer it.
fn as_answer(key: &str, commit: &str, on: &PendingOn, body: &str) -> PendingComment {
    let mut c = PendingComment { id: key.into(), body: body.into(), ..Default::default() };
    c.original_commit = Some(github::graph::Oid { oid: commit.into() });
    match on {
        PendingOn::Lines(at) => {
            (c.path, c.side) = (at.path.clone(), Some(at.side.clone()));
            (c.line, c.original_line, c.start_line) = (Some(at.line), Some(at.line), at.start_line);
        }
        PendingOn::File(path) => (c.path, c.subject_type) = (path.clone(), Some("FILE".into())),
        PendingOn::Thread { root, .. } => c.reply_to = Some(github::graph::CommentId { database_id: *root }),
    }
    c
}

/// The review as saved, with what waits in the outbox. `blocks` parses, or knows the text from last time.
pub(super) fn load(
    store: &Store,
    subject: &Subject,
    model: &mut Model,
    me: &github::models::User,
    mut blocks: impl FnMut(&mut Model, u64, Option<&str>, &str) -> std::sync::Arc<Vec<render::html::Block>>,
) {
    let names = reviews::names(store, &subject.repo, subject.number);
    let known: HashMap<&str, &str> = names.iter().map(|(key, id)| (id.as_str(), key.as_str())).collect();
    let extra = model.extra.pull_request.as_ref();
    let review = extra.and_then(|e| e.pending.iter().next()).cloned();
    let sides: HashMap<u64, bool> = extra
        .into_iter()
        .flat_map(|e| e.review_threads.iter())
        .filter_map(|t| Some((t.comments.iter().next()?.database_id, t.diff_side.as_deref()? == "LEFT")))
        .collect();
    model.reviewing = review.is_some();
    model.restarted = review.is_some() && reviews::restarted(store, &subject.repo, subject.number);
    let review = review.unwrap_or_default();
    let mut unsent: Vec<(OutboxEntry, String, PendingComment)> = vec![];
    for entry in store.outbox(Some(subject.account)).unwrap_or_default() {
        if let Ok(Action::Edit { repo, number, edit: Edit::Pending(PendingChange::Add { key, commit, on, body, .. }) }) =
            serde_json::from_str(&entry.action)
            && (&repo, number) == (&subject.repo, subject.number)
        {
            let comment = as_answer(&key, &commit, &on, &body);
            unsent.push((entry, key, comment));
        }
    }
    let mut total = review.comments.total_count;
    let mut comments = review.comments.nodes;
    for (entry, key, comment) in &unsent {
        let there = comments.iter().position(|c| c.id == *key || names.get(key) == Some(&c.id));
        match there {
            // Refused, and the answer without it isn't here yet.
            Some(_) if entry.state == OutboxState::Failed => total = total.saturating_sub(1),
            Some(_) => {}
            None => {
                comments.push(comment.clone());
                if entry.state != OutboxState::Failed {
                    (model.reviewing, total) = (true, total + 1);
                }
            }
        }
    }
    model.pending_count = total;
    model.pending = comments
        .into_iter()
        .map(|c| {
            let name = known.get(c.id.as_str()).copied().unwrap_or(&c.id);
            let key = key_of(name);
            let waiting = unsent.iter().find(|(_, key, _)| *key == name).map(|(entry, ..)| entry.clone());
            let post = Post {
                user: me.clone(),
                blocks: blocks(model, key, c.body_html.as_deref(), &c.body),
                waiting,
                ..Post::own(key, c.body)
            };
            let side = c.database_id.and_then(|id| sides.get(&id).copied());
            Pending {
                old_side: side.unwrap_or(c.side.as_deref() == Some("LEFT")),
                id: c.id,
                post,
                path: c.path,
                line: c.line,
                commit: c.original_commit.map(|c| c.oid).unwrap_or_default(),
                first_line: c.original_line,
                // Only of the lines as they are now.
                start: c.start_line.filter(|_| c.line.is_some()),
                whole: c.subject_type.as_deref() == Some("FILE"),
                reply_to: c.reply_to.map(|c| c.database_id),
                number: c.database_id,
            }
        })
        .collect();
}

/// How many comments, in words.
pub(super) fn count_of(n: u64) -> String {
    if n == 1 { "1 comment".into() } else { format!("{n} comments") }
}

impl ThreadPage {
    /// Pending replies to a thread.
    pub(super) fn pending_replies(&self, root: u64) -> impl Iterator<Item = usize> + '_ {
        self.model.pending.iter().enumerate().filter(move |(_, p)| p.reply_to == Some(root)).map(|(i, _)| i)
    }

    /// Whether it stands alone, and not in the thread that it answers.
    pub(super) fn is_apart(&self, pending: usize) -> bool {
        let to = self.model.pending[pending].reply_to;
        to.is_none_or(|root| self.model.threads.iter().all(|t| t.root != root))
    }

    /// A resolved thread is folded, but never over something that the user still has to submit.
    pub(super) fn shows_posts(&self, thread: usize) -> bool {
        let LineThread { root, resolved, .. } = self.model.threads[thread];
        !resolved || self.unfolded.contains(&root) || self.pending_replies(root).next().is_some()
    }

    pub(super) fn pending_rows(&self, pending: usize) -> Vec<Row> {
        self.post_rows(At::Pending(pending), &self.model.pending[pending].post)
    }

    pub(super) fn add_pending(&mut self, on: PendingOn, commit: String, body: String, cx: &mut Context<Self>) {
        // An empty review isn't one that anybody could have finished elsewhere.
        let review = self.model.extra.pull_request.as_ref().and_then(|e| e.pending.iter().next());
        let review = review.filter(|r| r.comments.total_count > 0).map(|r| r.id.clone()).unwrap_or_default();
        let change = PendingChange::Add { key: new_name(), review, commit, on, body };
        self.act(Edit::Pending(change), cx);
    }

    /// Answers a thread as part of the review.
    pub(super) fn reply_in_review(&mut self, root: u64, body: String, cx: &mut Context<Self>) {
        let id = self.model.threads.iter().find(|t| t.root == root).and_then(|t| t.id.clone());
        match id {
            Some(id) => self.add_pending(PendingOn::Thread { id, root }, self.shown_commit(), body, cx),
            // GitHub may refuse it, but then the text stays.
            None => self.act(Edit::Reply { to: root, body }, cx),
        }
    }

    pub(super) fn start_with_reply(&mut self, root: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(writing) = self.writing.take_if(|w| w.on == Target::Reply(root)) else { return };
        let body = writing.editor.read(cx).value(cx).trim().to_string();
        self.forget_writing(writing.on, cx);
        if !body.is_empty() {
            self.reply_in_review(root, body, cx);
        }
        self.focus.clone().focus(window, cx);
        self.arrange(cx);
    }

    /// Gives text whose comment is gone a place where the user sees it.
    pub(super) fn house(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.homeless.take() else { return };
        self.composer.update(cx, |field, cx| {
            let before = field.value(cx).trim_end().to_string();
            let gap = if before.is_empty() { "" } else { "\n\n" };
            field.set_value(format!("{before}{gap}{text}"), window, cx);
        });
        self.keep_draft(cx);
    }

    /// How many comments the saved review has, if there is one. The page may be a moment behind it.
    fn saved_review(&self, cx: &App) -> Option<u64> {
        let Subject { account, repo, number, .. } = &self.subject;
        let store = &hub(cx).read(cx).store;
        let answer: Option<PullExtraAnswer> =
            store.page_as(*account, &wants::pull_extra(repo, *number).key()).ok().flatten();
        let pull = answer?.repository?.pull_request?;
        pull.pending.iter().next().map(|r| r.comments.total_count)
    }

    /// How many comments the review has now, with what was added a moment ago.
    pub(super) fn count_pending(&self, cx: &App) -> u64 {
        self.saved_review(cx).unwrap_or_default().max(self.model.pending_count)
    }

    pub(super) fn has_saved_review(&self, cx: &App) -> bool {
        self.saved_review(cx).is_some()
    }

    /// Whether a review is being written, also one that was started a moment ago.
    pub(super) fn has_review(&self, cx: &App) -> bool {
        self.model.reviewing || self.has_saved_review(cx)
    }

    /// A field stays open while its comment goes on elsewhere: submitted on github.com, or deleted there.
    pub(super) fn follow_pending(&mut self, old: &Model, cx: &mut Context<Self>) {
        let Some(Writing { on: Target::Pending(key), editor, source }) = &self.writing else { return };
        let key = *key;
        if self.model.pending.iter().any(|p| p.post.key == key) {
            return;
        }
        let number = old.pending.iter().find(|p| p.post.key == key).and_then(|p| p.number);
        let text = editor.read(cx).value(cx).trim().to_string();
        let changed = text != source.trim() && !text.is_empty();
        self.forget_writing(Target::Pending(key), cx);
        let on = number.map(Remark::ReviewComment).filter(|on| self.model.post(*on).is_some());
        if let (Some(on), Some(writing)) = (on, &mut self.writing) {
            writing.on = Target::Edit(on);
            self.keep_writing(cx);
            return;
        }
        self.writing = None;
        if changed {
            self.homeless = Some(text);
        }
    }

    fn pending_index(&self, key: u64) -> Option<usize> {
        self.model.pending.iter().position(|p| p.post.key == key)
    }

    pub(super) fn change_pending(&mut self, key: u64, body: String, cx: &mut Context<Self>) {
        if let Some(i) = self.pending_index(key) {
            let id = self.model.pending[i].id.clone();
            self.act(Edit::Pending(PendingChange::Change { id, body }), cx);
        }
    }

    /// Closes the field of a pending comment and keeps what it says.
    pub(super) fn save_pending(&mut self, cx: &mut Context<Self>) {
        let Some(Writing { on: on @ Target::Pending(key), editor, source }) = &self.writing else { return };
        let (on, key, body) = (*on, *key, editor.read(cx).value(cx).trim().to_string());
        let changed = !body.is_empty() && body != source.trim();
        self.forget_writing(on, cx);
        self.writing = None;
        if changed {
            self.change_pending(key, body, cx);
        }
    }

    fn confirm_remove_pending(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Remove this comment?")
                .description("Nobody else has seen it. This can't be undone.")
                .show_cancel(true)
                .ok_text("Remove")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.remove_pending(key, cx));
                    true
                })
        });
    }

    pub(super) fn remove_pending(&mut self, key: u64, cx: &mut Context<Self>) {
        if let Some(i) = self.pending_index(key) {
            let id = self.model.pending[i].id.clone();
            self.act(Edit::Pending(PendingChange::Remove { id }), cx);
        }
    }

    fn confirm_cancel_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let count = self.count_pending(cx);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let what = match count {
                0 => "The review has no comments yet.".to_string(),
                n => format!("This deletes {}, here and on GitHub. It can't be undone.", count_of(n)),
            };
            dialog
                .title("Cancel this review?")
                .description(what)
                .show_cancel(true)
                .cancel_text("Keep it")
                .ok_text("Cancel review")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.cancel_review(count, cx));
                    true
                })
        });
    }

    pub(super) fn cancel_review(&mut self, count: u64, cx: &mut Context<Self>) {
        self.act(Edit::Pending(PendingChange::Cancel { count }), cx);
    }

    /// The text of a refused comment, on its file instead of the line that GitHub doesn't find.
    fn on_file_instead(entry: &OutboxEntry) -> Option<(PendingOn, String, String)> {
        let error = entry.error.as_deref()?;
        if entry.state != OutboxState::Failed || !(error.contains(MOVED) || error.contains(NO_LINE)) {
            return None;
        }
        match serde_json::from_str(&entry.action).ok()? {
            Action::Edit {
                edit:
                    Edit::Pending(PendingChange::Add {
                        on: PendingOn::Lines(LineComment { path, .. }), commit, body, ..
                    }),
                ..
            } => Some((PendingOn::File(path), commit, body)),
            _ => None,
        }
    }

    pub(super) fn comment_on_file_instead(&mut self, entry: &OutboxEntry, cx: &mut Context<Self>) {
        let Some((on, commit, body)) = Self::on_file_instead(entry) else { return };
        // First the new one: closing the app in between must not lose the text.
        self.add_pending(on, commit, body, cx);
        self.discard(entry, cx);
    }

    pub(super) fn file_instead(&self, entry: &OutboxEntry, cx: &mut Context<Self>) -> Option<Button> {
        Self::on_file_instead(entry)?;
        let entry = entry.clone();
        Some(
            Button::new(("on-file", entry.id as u64))
                .small()
                .label("Comment on the file")
                .on_click(cx.listener(move |this, _, _, cx| this.comment_on_file_instead(&entry, cx))),
        )
    }

    // Drawing

    pub(super) fn pending_head(&self, pending: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Pending { post, .. } = &self.model.pending[pending];
        let apart = self.is_apart(pending);
        let (key, source) = (post.key, post.source.clone());
        let editing = matches!(&self.writing, Some(w) if w.on == Target::Pending(key));
        let buttons =
            (!editing && !self.model.pending[pending].is_refused()).then(|| {
                hstack(2.)
                    .flex_none()
                    .child(Button::new(("edit-pending", key)).ghost().small().label("Edit").on_click(
                        cx.listener(move |this, _, window, cx| this.write(Target::Pending(key), &source, window, cx)),
                    ))
                    .child(
                        Button::new(("remove-pending", key)).ghost().small().label("Remove").on_click(
                            cx.listener(move |this, _, window, cx| this.confirm_remove_pending(key, window, cx)),
                        ),
                    )
            });
        let place = apart.then(|| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(self.model.pending[pending].place())
        });
        div()
            .pl(px(self.thread_left()))
            .when(apart, |d| d.pt(px(if self.tab == super::Tab::Files { 12. } else { 16. })))
            .child(
                hstack(8.)
                    .w_full()
                    .max_w(px(self.thread_width()))
                    .px(px(16.))
                    .pt(px(8.))
                    .min_h(px(46.))
                    .bg(color(p.bg_default))
                    .border_l_1()
                    .border_r_1()
                    .border_color(color(if apart { p.border_attention_muted } else { p.border_default }))
                    .when(apart, |d| d.border_t_1().rounded_t(px(6.)))
                    .child(avatar(self.subject.account, &post.user.avatar_url, 24., cx))
                    .child(login(self.subject.account, &post.user.login))
                    .child(tag("Pending", p.fg_attention, p.border_attention_muted))
                    .map(|d| match place {
                        Some(place) => d.child(place),
                        None => d.child(div().flex_1()),
                    })
                    .children(buttons),
            )
            .into_any_element()
    }

    /// Above the merge box: what the user still has to submit.
    pub(super) fn review_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let count = self.model.pending_count;
        let text = match count {
            0 => "It has no comments yet.".to_string(),
            1 => "1 comment is pending. Only you can see it until you submit the review.".into(),
            n => format!("{n} comments are pending. Only you can see them until you submit the review."),
        };
        let restarted = self.model.restarted.then(|| {
            div().text_color(color(p.fg_attention)).child(
                "The review you were writing was submitted or canceled on github.com. The comments that still \
                 waited here started a new one.",
            )
        });
        let words = vstack(2.)
            .flex_1()
            .min_w(px(220.))
            .child(strong("Finish your review"))
            .child(div().text_color(color(p.fg_muted)).child(text))
            .children(restarted);
        let buttons = hstack(8.)
            .flex_none()
            .child(
                Button::new("cancel-pending-review")
                    .label("Cancel review")
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_cancel_review(window, cx))),
            )
            .child(Button::new("finish-review").primary().label("Finish your review").on_click(cx.listener(
                |this, _, window, cx| {
                    this.set_tab(super::Tab::Files, window, cx);
                    this.open_review(window, cx);
                },
            )));
        div()
            .pl(px(GUTTER))
            .pt(px(24.))
            .child(
                hstack(12.)
                    .flex_wrap()
                    .p(px(16.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_attention_muted))
                    .bg(color(p.bg_default))
                    .child(words)
                    .child(buttons),
            )
            .into_any_element()
    }
}
