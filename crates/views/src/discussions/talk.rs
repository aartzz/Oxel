//! Writing in a discussion, and everything else that changes it.

use std::{collections::HashSet, time::Duration};

use github::discussions::{Discussion, Poll};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::{OutboxEntry, OutboxState};
use sync::{
    Action, Priority,
    discussions::{DiscussionChange, PENDING, about},
    editing,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputState, Octicon, PopupMenuItem,
    WindowExt, color, octicon,
};

use super::page::{DiscussionPage, Kind, Line, Post, emoji, user};
use crate::{
    How, Route,
    bits::{grouped, hstack, page_room, strong, vstack},
    editor::{EditorEvent, MarkdownEditor},
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
};

/// GitHub's names of the reactions, in its order.
const REACTIONS: [&str; 8] = ["THUMBS_UP", "THUMBS_DOWN", "LAUGH", "HOORAY", "CONFUSED", "HEART", "ROCKET", "EYES"];

const REASONS: [(&str, &str); 6] = [
    ("SPAM", "Spam"),
    ("ABUSE", "Abuse"),
    ("OFF_TOPIC", "Off topic"),
    ("OUTDATED", "Outdated"),
    ("DUPLICATE", "Duplicate"),
    ("RESOLVED", "Resolved"),
];

const CLOSE: [(&str, &str); 3] =
    [("RESOLVED", "Close as resolved"), ("OUTDATED", "Close as outdated"), ("DUPLICATE", "Close as duplicate")];

/// What the field between the comments is for. The names are GraphQL's ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Writing {
    Reply(String),
    Change(String),
}

pub(super) struct Talking {
    composer: Entity<MarkdownEditor>,
    pub writing: Option<(Writing, Entity<MarkdownEditor>)>,
    /// The title, while it's being changed.
    title: Option<Entity<InputState>>,
    pub labels: Option<Entity<Picker>>,
    /// The chosen option of a poll. A vote can't be taken back, so it needs a second click.
    choice: Option<String>,
    save: Option<Task<()>>,
    pub refused: Vec<(OutboxEntry, String)>,
}

impl Talking {
    pub fn new(account: u64, repo: &str, draft: String, window: &mut Window, cx: &mut Context<DiscussionPage>) -> Self {
        let repo = repo.to_string();
        let composer = cx.new(|cx| MarkdownEditor::new(account, repo, "Write a comment", draft, (4, 16), window, cx));
        Self { composer, writing: None, title: None, labels: None, choice: None, save: None, refused: vec![] }
    }
}

pub(super) fn draft_key(account: u64, repo: &str, number: u64) -> String {
    format!("discussion-comment:{account}:{repo}#{number}")
}

/// Changes to this discussion that GitHub refused.
fn refused(account: u64, on: (&str, u64), cx: &App) -> Vec<(OutboxEntry, String)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    let failed = entries.into_iter().filter(|entry| entry.state == OutboxState::Failed);
    let ours = failed.filter_map(|entry| {
        let Action::Discussion { repo, number, change } = serde_json::from_str(&entry.action).ok()? else {
            return None;
        };
        let words = match change {
            DiscussionChange::Comment { .. } => "Comment not sent",
            DiscussionChange::ChangeComment { .. } => "Comment not changed",
            DiscussionChange::DeleteComment { .. } => "Comment not deleted",
            DiscussionChange::Hide { .. } => "Comment not hidden or shown",
            DiscussionChange::Answer { .. } => "Answer not changed",
            DiscussionChange::Vote { .. } => "Vote not sent",
            DiscussionChange::Upvote { .. } => "Upvote not changed",
            DiscussionChange::React { .. } => "Reaction not changed",
            DiscussionChange::Delete { .. } => "Discussion not deleted",
            _ => "Discussion not changed",
        };
        ((&*repo, number) == on).then(|| (entry, words.to_string()))
    });
    ours.collect()
}

impl DiscussionPage {
    pub(super) fn connect_talk(&mut self, cx: &mut Context<Self>) {
        cx.subscribe(&self.talk.composer, |this, _, event: &EditorEvent, cx| {
            let EditorEvent::Change = event;
            this.talk.save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(350)).await;
                let _ = this.update(cx, |this, cx| this.keep_draft(cx));
            }));
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        self.look_at_outbox(cx);
    }

    fn keep_draft(&self, cx: &App) {
        let (store, key) = (&hub(cx).read(cx).store, draft_key(self.account, &self.repo, self.number));
        let text = self.talk.composer.read(cx).value(cx);
        let _ = if text.trim().is_empty() {
            store.forget_setting(&key)
        } else {
            store.set_setting(&key, &text.to_string())
        };
    }

    pub(super) fn look_at_outbox(&mut self, cx: &mut Context<Self>) {
        self.talk.refused = refused(self.account, (&self.repo, self.number), cx);
        cx.notify();
    }

    /// Who can be mentioned.
    pub(super) fn set_people(&self, cx: &mut Context<Self>) {
        let mut seen = HashSet::new();
        let people = self.posts.iter().filter_map(|post| post.comment.author.as_ref());
        let people: Vec<_> = people.filter(|a| seen.insert(a.login.clone())).map(|a| user(Some(a))).collect();
        let (author, number) =
            (self.discussion.as_ref().and_then(|d| d.author.as_ref()).map(|a| a.login.clone()), self.number);
        self.talk.composer.update(cx, |editor, _| {
            editor.set_people(people);
            editor.set_about(author, number);
        });
    }

    pub(super) fn act(&self, change: DiscussionChange, cx: &App) -> bool {
        let action = Action::Discussion { repo: self.repo.clone(), number: self.number, change };
        hub(cx).read(cx).engine.act(self.account, action).is_ok()
    }

    /// Whether the user may write here. A locked discussion is only open to those who can push.
    pub(super) fn may_write(&self) -> bool {
        self.can_write || self.discussion.as_ref().is_some_and(|d| !d.locked)
    }

    pub(super) fn writes(&self, writing: &Writing) -> bool {
        self.talk.writing.as_ref().is_some_and(|(open, _)| open == writing)
    }

    pub(super) fn write(&mut self, writing: Writing, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((open, editor)) = &self.talk.writing {
            // Nothing that was typed goes away because of a click on another comment.
            if *open == writing || !editor.read(cx).value(cx).trim().is_empty() {
                return editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
        }
        let (account, repo) = (self.account, self.repo.clone());
        let hint = if matches!(writing, Writing::Reply(_)) { "Write a reply" } else { "Write a comment" };
        let editor = cx.new(|cx| MarkdownEditor::new(account, repo, hint, text, (3, 16), window, cx));
        cx.subscribe(&editor, |this, _, _: &EditorEvent, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        self.talk.writing = Some((writing, editor.clone()));
        self.load(None, cx);
        self.show_field();
        // Its height is only known once it was drawn.
        cx.on_next_frame(window, |this, window, cx| {
            this.show_field();
            cx.on_next_frame(window, |this, _, cx| {
                this.show_field();
                cx.notify();
            });
            cx.notify();
        });
        window.defer(cx, move |window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    }

    fn show_field(&self) {
        if let Some(at) = self.lines.iter().position(|line| matches!(line, Line::Field(_))) {
            self.list.scroll_to_reveal_item(at);
        }
    }

    fn stop_writing(&mut self, cx: &mut Context<Self>) {
        self.talk.writing = None;
        self.load(None, cx);
    }

    fn send_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(discussion) = self.discussion.as_ref().map(|d| d.id.clone()) else { return };
        let body = self.talk.composer.read(cx).value(cx).trim().to_string();
        if body.is_empty() || !self.act(DiscussionChange::Comment { discussion, reply_to: None, body }, cx) {
            return;
        }
        self.talk.composer.update(cx, |editor, cx| editor.set_value("", window, cx));
        self.keep_draft(cx);
        self.list.remeasure();
        cx.notify();
    }

    fn send_writing(&mut self, cx: &mut Context<Self>) {
        let (Some((writing, editor)), Some(d)) = (&self.talk.writing, &self.discussion) else { return };
        let body = editor.read(cx).value(cx).trim().to_string();
        let change = match writing {
            Writing::Reply(to) => {
                DiscussionChange::Comment { discussion: d.id.clone(), reply_to: Some(to.clone()), body: body.clone() }
            }
            Writing::Change(id) if *id == d.id => {
                DiscussionChange::Edit { discussion: id.clone(), title: None, body: Some(body.clone()), category: None }
            }
            Writing::Change(id) => DiscussionChange::ChangeComment { comment: id.clone(), body: body.clone() },
        };
        if !body.is_empty() && self.act(change, cx) {
            self.stop_writing(cx);
        }
    }

    /// Cmd-Enter sends the field that the cursor is in.
    pub(super) fn send_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = |editor: &Entity<MarkdownEditor>, window: &Window, cx: &App| {
            editor.focus_handle(cx).contains_focused(window, cx)
        };
        if self.talk.writing.as_ref().is_some_and(|(_, editor)| inside(editor, window, cx)) {
            self.send_writing(cx);
        } else if inside(&self.talk.composer, window, cx) {
            self.send_composer(window, cx);
        }
    }

    fn ask_to_delete(&self, comment: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let (title, button) = match comment {
            Some(_) => ("Delete this comment?", "Delete comment"),
            None => ("Delete this discussion?", "Delete discussion"),
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, comment) = (view.clone(), comment.clone());
            dialog.title(title).description("This can't be undone.").show_cancel(true).ok_text(button).on_ok(
                move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| match comment.clone() {
                        Some(comment) => drop(this.act(DiscussionChange::DeleteComment { comment }, cx)),
                        None => this.delete(cx),
                    });
                    true
                },
            )
        });
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(discussion) = self.discussion.as_ref().map(|d| d.id.clone()) else { return };
        if self.act(DiscussionChange::Delete { discussion }, cx) {
            let (account, route) = (self.account, Route::discussions(self.repo.clone()));
            hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
        }
    }

    // The title

    fn change_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.discussion.as_ref().map(|d| d.title.clone()) else { return };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Title").default_value(title));
        input.update(cx, |input, cx| input.focus(window, cx));
        self.talk.title = Some(input);
        cx.notify();
    }

    pub(super) fn title_field(&self, cx: &mut Context<Self>) -> Option<Div> {
        let input = self.talk.title.as_ref()?;
        let cancel = Button::new("keep-title").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
            this.talk.title = None;
            cx.notify();
        }));
        let save = Button::new("save-title").primary().label("Save").on_click(cx.listener(|this, _, _, cx| {
            let (Some(input), Some(d)) = (this.talk.title.clone(), &this.discussion) else { return };
            let title = input.read(cx).value().trim().to_string();
            let (same, discussion) = (title == d.title, d.id.clone());
            let change = DiscussionChange::Edit { discussion, title: Some(title.clone()), body: None, category: None };
            if !title.is_empty() && (same || this.act(change, cx)) {
                this.talk.title = None;
                cx.notify();
            }
        }));
        let field = div().flex_1().min_w_0().child(Input::new(input).aria_label("Title"));
        Some(hstack(8.).child(field).child(cancel).child(save))
    }

    // Labels

    fn known_labels(&self, cx: &App) -> Option<Vec<Value>> {
        let all = hub(cx).read(cx).saved::<Vec<Value>>(self.account, &editing::labels(&self.repo))?;
        // GraphQL's id is called `node_id` here.
        let shape = |l: &Value| {
            serde_json::json!({
                "id": l["node_id"], "name": l["name"], "color": l["color"], "description": l["description"],
            })
        };
        Some(all.iter().map(shape).collect())
    }

    pub(super) fn labels_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(picker) = self.talk.labels.clone() {
            let items = self.known_labels(cx).map(|all| label_items(&all)).unwrap_or_default();
            picker.update(cx, |picker, cx| picker.set_items(items, false, cx));
        }
    }

    fn open_labels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.talk.labels.take().is_some() {
            return cx.notify();
        }
        let Some(d) = &self.discussion else { return };
        let now: Vec<String> = d.labels.iter().map(|l| l.name.clone()).collect();
        let want = editing::labels(&self.repo);
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, 600);
        let known = self.known_labels(cx).map(|all| label_items(&all));
        let loading = known.is_none();
        let chosen = now.clone();
        let picker = cx.new(|cx| {
            Picker::new("Apply labels", "Filter labels", true, known.unwrap_or_default(), chosen, window, cx)
                .with_loading(loading)
        });
        cx.subscribe(&picker, move |this, _, event: &PickerEvent, cx| {
            this.talk.labels = None;
            if let PickerEvent::Close(chosen) = event {
                this.set_labels(&now, chosen, cx);
            }
            cx.notify();
        })
        .detach();
        self.talk.labels = Some(picker);
        cx.notify();
    }

    fn set_labels(&self, now: &[String], chosen: &[String], cx: &App) {
        let (Some(all), Some(d)) = (self.known_labels(cx), &self.discussion) else { return };
        let named = |names: &[String]| {
            all.iter().filter(|l| names.iter().any(|n| l["name"] == n.as_str())).cloned().collect::<Vec<_>>()
        };
        let ids = |names: &[String], without: &[String]| {
            let names: Vec<_> = names.iter().filter(|n| !without.contains(n)).cloned().collect();
            named(&names).iter().filter_map(|l| Some(l["id"].as_str()?.to_string())).collect::<Vec<_>>()
        };
        let (added, removed) = (ids(chosen, now), ids(now, chosen));
        if !added.is_empty() || !removed.is_empty() {
            let labels = named(chosen);
            self.act(DiscussionChange::Labels { discussion: d.id.clone(), labels, added, removed }, cx);
        }
    }

    // Drawing

    /// The field for a reply, or for the new text of a comment.
    pub(super) fn field(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some((writing, editor)) = &self.talk.writing else { return div() };
        let empty = editor.read(cx).value(cx).trim().is_empty();
        let label = if matches!(writing, Writing::Change(_)) { "Save" } else { "Reply" };
        let cancel = Button::new("cancel-writing").label("Cancel");
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| this.stop_writing(cx)));
        let send = Button::new("send-writing").primary().label(label).disabled(empty);
        let send = send.on_click(cx.listener(|this, _, _, cx| this.send_writing(cx)));
        vstack(8.)
            .max_w(px(page_room(window)))
            .px(px(16.))
            .pb(px(14.))
            .child(editor.clone())
            .child(hstack(8.).justify_end().child(cancel).child(send))
    }

    /// Below the last comment.
    pub(super) fn composer(&self, d: &Discussion, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let state = if d.closed {
            let reopen = Button::new("reopen").label("Reopen discussion").on_click(cx.listener(|this, _, _, cx| {
                if let Some(d) = &this.discussion {
                    this.act(DiscussionChange::Reopen { discussion: d.id.clone() }, cx);
                }
            }));
            d.viewer_can_reopen.then(|| reopen.into_any_element())
        } else {
            let (view, id) = (cx.weak_entity(), d.id.clone());
            let close = Button::new("close").label("Close discussion").dropdown_caret(true);
            let close = close.dropdown_menu(move |menu, _, _| {
                CLOSE.iter().fold(menu, |menu, (reason, label)| {
                    let change = DiscussionChange::Close { discussion: id.clone(), reason: (*reason).into() };
                    menu.item(changes(*label, &view, change))
                })
            });
            d.viewer_can_close.then(|| close.into_any_element())
        };
        if !self.may_write() {
            let words = "This discussion is locked. Only people who can push to the repository can comment.";
            return hstack(8.)
                .pb(px(48.))
                .text_color(color(p.fg_muted))
                .child(octicon(Octicon::Lock, p.fg_muted))
                .child(div().flex_1().min_w_0().child(words))
                .children(state);
        }
        let empty = self.talk.composer.read(cx).value(cx).trim().is_empty();
        let send = Button::new("send-comment").primary().label("Comment").disabled(empty);
        let send = send.on_click(cx.listener(|this, _, window, cx| this.send_composer(window, cx)));
        vstack(8.)
            .pb(px(48.))
            .child(strong("Add a comment"))
            .child(self.talk.composer.clone())
            .child(hstack(8.).justify_end().children(state).child(send))
    }

    pub(super) fn reply_button(&self, at: usize, cx: &mut Context<Self>) -> Div {
        let id = self.posts[at].comment.id.clone();
        let reply = Button::new(("reply", at)).small().label("Write a reply");
        let reply = reply.on_click(cx.listener(move |this, _, window, cx| {
            this.write(Writing::Reply(id.clone()), String::new(), window, cx);
        }));
        hstack(0.).px(px(16.)).py(px(10.)).border_t_1().border_color(color(cx.palette().border_muted)).child(reply)
    }

    /// Upvotes, reactions, and the button for an answer.
    pub(super) fn pills(&self, at: usize, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let Post { kind, comment, .. } = &self.posts[at];
        let pill = |id: (&'static str, usize), on: bool, text: String, what: String| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(what)
                .flex()
                .items_center()
                .h(px(26.))
                .px(px(8.))
                .rounded_full()
                .border_1()
                .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
                .when(on, |d| d.bg(color(p.bg_accent_muted)))
                .text_size(px(12.))
                .text_color(color(if on { p.fg_accent } else { p.fg_muted }))
                .child(text)
        };
        let press = |d: Stateful<Div>, may: bool, change: DiscussionChange| {
            d.when(may, |d| {
                d.cursor_pointer().hover(|s| s.bg(color(p.bg_neutral_muted))).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.act(change.clone(), cx);
                    },
                ))
            })
        };
        let id = &comment.id;
        let up = !comment.viewer_has_upvoted;
        let votes = grouped(comment.upvote_count);
        let what = if up { "Upvote" } else { "Remove upvote" };
        let votes = pill(("upvote", at), !up, format!("↑ {votes}"), format!("{what}, {votes} so far"));
        let votes = press(votes, comment.viewer_can_upvote, DiscussionChange::Upvote { on: id.clone(), up });
        let given = comment.reaction_groups.iter().filter(|r| r.reactors.total_count > 0).map(|r| {
            let (mine, n) = (r.viewer_has_reacted, grouped(r.reactors.total_count));
            let place = REACTIONS.iter().position(|c| *c == r.content).unwrap_or(0);
            let name = r.content.to_lowercase().replace('_', " ");
            let text = format!("{} {n}", emoji(&r.content));
            let change = DiscussionChange::React { on: id.clone(), content: r.content.clone(), add: !mine };
            press(
                pill(("reaction", at * 8 + place), mine, text, format!("{name}, {n}")),
                comment.viewer_can_react,
                change,
            )
        });
        let given: Vec<_> = given.collect();
        let (view, on, groups) = (cx.weak_entity(), id.clone(), comment.reaction_groups.clone());
        let react = Button::new(("react", at)).ghost().small().icon(Octicon::Smiley).tooltip("Add a reaction");
        let react = react.dropdown_menu(move |menu, _, _| {
            REACTIONS.iter().fold(menu, |menu, content| {
                let mine = groups.iter().any(|g| g.content == *content && g.viewer_has_reacted);
                let change = DiscussionChange::React { on: on.clone(), content: (*content).into(), add: !mine };
                menu.item(changes(emoji(content), &view, change).checked(mine))
            })
        });
        let answer = |on: bool| {
            let change = DiscussionChange::Answer { comment: id.clone(), on };
            let button =
                Button::new(("answer", at)).small().label(if on { "Mark as answer" } else { "Unmark as answer" });
            let button = if on { button.icon(Octicon::Check) } else { button };
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.act(change.clone(), cx);
            }))
        };
        let answer = match comment {
            _ if *kind != Kind::Comment => None,
            c if c.is_answer && c.viewer_can_unmark_as_answer => Some(answer(false)),
            c if !c.is_answer && c.viewer_can_mark_as_answer => Some(answer(true)),
            _ => None,
        };
        hstack(6.)
            .flex_wrap()
            .when(*kind != Kind::Reply, |d| d.child(votes))
            .children(given)
            .when(comment.viewer_can_react, |d| d.child(react))
            .child(div().flex_1())
            .children(answer)
    }

    /// What a comment's or the question's menu has.
    pub(super) fn more(&self, at: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Post { kind, comment, .. } = &self.posts[at];
        if *kind == Kind::Answer || comment.id.starts_with(PENDING) {
            return None;
        }
        let d = self.discussion.as_ref().filter(|_| *kind == Kind::Question).map(|d| (d.locked, d.viewer_can_delete));
        let (view, c, can_write) = (cx.weak_entity(), comment.clone(), self.can_write);
        let more = Button::new(("more-post", at)).ghost().small().icon(Octicon::KebabHorizontal).tooltip("More");
        let more = more.dropdown_menu(move |menu, _, _| {
            let (url, id) = (c.url.clone(), c.id.clone());
            let mut menu = menu.item(
                PopupMenuItem::new("Copy link")
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))),
            );
            if c.viewer_can_update {
                let (edit, id, text) = (view.clone(), id.clone(), c.body.clone());
                menu = menu.separator().item(PopupMenuItem::new("Edit").on_click(move |_, window, cx| {
                    let _ = edit.update(cx, |this, cx| {
                        this.write(Writing::Change(id.clone()), text.clone(), window, cx);
                    });
                }));
                if d.is_some() {
                    let edit = view.clone();
                    menu = menu.item(PopupMenuItem::new("Edit title").on_click(move |_, window, cx| {
                        let _ = edit.update(cx, |this, cx| this.change_title(window, cx));
                    }));
                }
            }
            if let Some((locked, _)) = d.filter(|_| can_write) {
                let label = if locked { "Unlock conversation" } else { "Lock conversation" };
                menu = menu.item(changes(label, &view, DiscussionChange::Lock { discussion: id.clone(), on: !locked }));
            }
            if c.viewer_can_minimize {
                menu = menu.separator();
                if c.is_minimized {
                    let change = DiscussionChange::Hide { comment: id.clone(), reason: None };
                    menu = menu.item(changes("Unhide", &view, change));
                } else {
                    menu = menu.label("Hide as");
                    for (reason, label) in REASONS {
                        let change = DiscussionChange::Hide { comment: id.clone(), reason: Some(reason.into()) };
                        menu = menu.item(changes(label, &view, change));
                    }
                }
            }
            if d.map_or(c.viewer_can_delete, |(_, may)| may) {
                let (view, comment) = (view.clone(), d.is_none().then(|| id.clone()));
                menu = menu.separator().item(PopupMenuItem::new("Delete").danger().on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.ask_to_delete(comment.clone(), window, cx));
                }));
            }
            menu
        });
        Some(more.into_any_element())
    }

    /// The choices of a poll before voting.
    pub(super) fn choices(&self, poll: &Poll, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let options = poll.options.iter().enumerate().map(|(i, option)| {
            let on = self.talk.choice.as_ref() == Some(&option.id);
            let dot = div().size(px(8.)).rounded_full().bg(color(p.bg_accent_emphasis));
            let ring = div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
                .when(on, |d| d.child(dot));
            let id = option.id.clone();
            div()
                .id(("choice", i))
                .role(Role::RadioButton)
                .aria_label(option.option.clone())
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(4.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.talk.choice = Some(id.clone());
                    cx.notify();
                }))
                .child(ring)
                .child(div().min_w_0().child(option.option.clone()))
        });
        let options: Vec<_> = options.collect();
        let choice = self.talk.choice.clone().filter(|c| poll.options.iter().any(|o| o.id == *c));
        let vote = Button::new("vote").small().primary().label("Vote").disabled(choice.is_none());
        let vote = vote.on_click(cx.listener(move |this, _, _, cx| {
            if let Some(option) = choice.clone() {
                this.act(DiscussionChange::Vote { option }, cx);
            }
        }));
        vstack(4.).children(options).child(hstack(0.).pt(px(8.)).child(vote))
    }

    /// The pencil or gear beside a title in the column at the right.
    pub(super) fn category_menu(&self, d: &Discussion, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !d.viewer_can_update {
            return None;
        }
        let answer = hub(cx).read(cx).saved::<Value>(self.account, &about(&self.repo))?;
        let known = github::discussions::About::read(&answer)?;
        let (view, id, now, may) = (cx.weak_entity(), d.id.clone(), d.category.id.clone(), known.can_write());
        let menu = Button::new("change-category").ghost().small().icon(Octicon::Gear).tooltip("Change category");
        let menu = menu.dropdown_menu(move |menu, _, _| {
            let all = known.discussion_categories.iter().filter(|c| may || c.slug != "announcements");
            all.fold(menu, |menu, c| {
                let category = Some(c.id.clone());
                let change = DiscussionChange::Edit { discussion: id.clone(), title: None, body: None, category };
                menu.item(changes(format!("{} {}", c.emoji(), c.name), &view, change).checked(c.id == now))
            })
        });
        Some(menu.into_any_element())
    }

    pub(super) fn labels_button(&self, d: &Discussion, cx: &mut Context<Self>) -> Option<Div> {
        let button = Button::new("change-labels").ghost().small().icon(Octicon::Gear).tooltip("Change labels");
        let button = button.on_click(cx.listener(|this, _, window, cx| this.open_labels(window, cx)));
        let open = self
            .talk
            .labels
            .clone()
            .map(|picker| deferred(div().absolute().top(px(28.)).right_0().child(picker)).with_priority(1));
        d.viewer_can_label.then(|| div().relative().child(button).children(open))
    }

    pub(super) fn subscribe_button(&self, d: &Discussion, cx: &mut Context<Self>) -> Button {
        let on = d.viewer_subscription == "SUBSCRIBED";
        let state = if on { "UNSUBSCRIBED" } else { "SUBSCRIBED" };
        let change = DiscussionChange::Subscribe { discussion: d.id.clone(), state: state.into() };
        let button = Button::new("subscribe").small().icon(if on { Octicon::BellSlash } else { Octicon::Bell });
        button.label(if on { "Unsubscribe" } else { "Subscribe" }).on_click(cx.listener(move |this, _, _, cx| {
            this.act(change.clone(), cx);
        }))
    }

    /// Lock and delete, at the end of the column.
    pub(super) fn last_buttons(&self, d: &Discussion, cx: &mut Context<Self>) -> Option<Div> {
        let locked = d.locked;
        let lock = DiscussionChange::Lock { discussion: d.id.clone(), on: !locked };
        let lock = Button::new("lock")
            .ghost()
            .small()
            .icon(if locked { Octicon::Unlock } else { Octicon::Lock })
            .label(if locked { "Unlock conversation" } else { "Lock conversation" })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.act(lock.clone(), cx);
            }));
        let delete = Button::new("delete").ghost().small().icon(Octicon::Trash).label("Delete discussion");
        let delete = delete.on_click(cx.listener(|this, _, window, cx| this.ask_to_delete(None, window, cx)));
        let (may_lock, may_delete) = (self.can_write, d.viewer_can_delete);
        (may_lock || may_delete).then(|| {
            vstack(4.)
                .items_start()
                .ml(px(-10.))
                .when(may_lock, |d| d.child(lock))
                .when(may_delete, |d| d.child(delete))
        })
    }
}

fn label_items(all: &[Value]) -> Vec<PickerItem> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let item = |l: &Value| PickerItem {
        id: text(&l["name"]),
        title: text(&l["name"]),
        detail: Some(text(&l["description"])).filter(|d| !d.is_empty()),
        visual: PickerVisual::Color(u32::from_str_radix(&text(&l["color"]), 16).unwrap_or(0x00ed_eded)),
    };
    all.iter().map(item).collect()
}

/// A line of a menu that makes a change.
fn changes(
    label: impl Into<SharedString>,
    view: &WeakEntity<DiscussionPage>,
    change: DiscussionChange,
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(label).on_click(move |_, _, cx| {
        let _ = view.update(cx, |this, cx| this.act(change.clone(), cx));
    })
}
