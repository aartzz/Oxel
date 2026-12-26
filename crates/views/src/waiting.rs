//! Changes that GitHub doesn't have yet: written offline, on their way, or refused.

use std::collections::HashMap;

use github::models::{Issue, TimelineEvent};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{Action, Edit, Priority, commit_talk::CommitTalk, discussions::DiscussionChange, gists::GistChange, wants};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Textarea, TextareaState, color, octicon, time};

use crate::{
    Page, Route,
    bits::{counter, heading, hstack, list_box, page_column, strong, vstack},
    hub,
};

/// Longer texts are cut here. The thread has the whole.
const LINES: usize = 12;

/// What a change does and where, in words.
#[derive(Debug, PartialEq)]
struct Told {
    what: &'static str,
    place: String,
    route: Option<Route>,
    /// The issue or pull request it is about.
    thread: Option<(String, u64)>,
}

fn tell(action: &Action) -> Told {
    let at =
        |what, repo: &String| Told { what, place: repo.clone(), route: Some(Route::Repo(repo.clone())), thread: None };
    let alone = |what, place: String| Told { what, place, route: None, thread: None };
    match action {
        Action::Edit { repo, number, edit } => Told {
            what: tell_edit(edit),
            place: format!("{repo}#{number}"),
            // Its page finds out by itself whether it is a pull request.
            route: Some(Route::Issue { repo: repo.clone(), number: *number }),
            thread: Some((repo.clone(), *number)),
        },
        Action::MarkRead { .. } | Action::MarkAllRead { .. } => alone("Mark as read", "Inbox".into()),
        Action::MarkDone { .. } => alone("Mark as done", "Inbox".into()),
        Action::Unsubscribe { .. } => alone("Unsubscribe", "Inbox".into()),
        Action::Discussion { repo, number, change } => {
            let what = match change {
                DiscussionChange::New { .. } => "New discussion",
                DiscussionChange::Comment { .. } => "Comment on a discussion",
                _ => "Change a discussion",
            };
            match *number {
                0 => at(what, repo),
                number => Told {
                    what,
                    place: format!("{repo}#{number}"),
                    route: Some(Route::Discussion { repo: repo.clone(), number }),
                    thread: None,
                },
            }
        }
        Action::CommitTalk { repo, sha, change } => Told {
            what: if matches!(change, CommitTalk::Add { .. }) { "Comment on a commit" } else { "Change a comment" },
            place: format!("{repo}@{}", sha.get(..7).unwrap_or(sha)),
            route: Some(Route::Commit { repo: repo.clone(), sha: sha.clone() }),
            thread: None,
        },
        Action::Gist { change: GistChange::Comment { .. } } => alone("Comment on a gist", "Gist".into()),
        Action::Gist { .. } => alone("Change a gist", "Gist".into()),
        Action::CreateIssue { repo, title, .. } => alone("New issue", format!("{repo}: {title}")),
        Action::CreatePull { repo, title, .. } => alone("New pull request", format!("{repo}: {title}")),
        Action::Star { repo, starred } => at(if *starred { "Star" } else { "Unstar" }, repo),
        Action::Watch { repo, .. } => at("Change what you watch", repo),
        Action::Follow { login, on } => Told {
            what: if *on { "Follow" } else { "Unfollow" },
            place: login.clone(),
            route: Some(Route::profile(login.clone())),
            thread: None,
        },
        Action::Run { repo, .. } => at("Change a workflow run", repo),
        Action::Agent { repo, .. } => at("Something for Copilot", repo),
        Action::Space { .. } => alone("Change a Copilot space", String::new()),
        Action::Wiki { repo, .. } => at("Change the wiki", repo),
        Action::Project { owner, number, .. } => alone("Change a project", format!("{owner} #{number}")),
        Action::Branch { repo, .. } => at("Change a branch", repo),
        Action::About { repo, .. } => at("Change the description", repo),
        Action::Alert { repo, .. } => at("Change a security alert", repo),
        Action::Advisory { repo, .. } => at("Change an advisory", repo),
        Action::RepoSetting { repo, .. } => at("Change the settings", repo),
        Action::Commit(_) => alone("Commit files", String::new()),
        Action::CreateRepo(_) => alone("New repository", String::new()),
        Action::CreateProject(_) => alone("New project", String::new()),
        Action::Fork(_) => alone("New fork", String::new()),
        Action::SyncFork { repo, .. } => at("Update a fork", repo),
        Action::Release { repo, .. } => at("Change a release", repo),
        Action::Label { repo, .. } => at("Change a label", repo),
        Action::Milestone { repo, .. } => at("Change a milestone", repo),
        Action::Me { .. } => alone("Change your account", String::new()),
        Action::Stack { repo, .. } => at("Change a stack", repo),
    }
}

fn tell_edit(edit: &Edit) -> &'static str {
    match edit {
        Edit::Comment { .. } => "Comment",
        Edit::Reply { .. } => "Reply",
        Edit::FileComment { .. } => "Comment on a file",
        Edit::Review { .. } => "Review",
        Edit::Pending(_) => "Part of a review",
        Edit::ChangeComment { .. } => "Edit a comment",
        Edit::DeleteComment { .. } => "Delete a comment",
        Edit::Hide { .. } => "Hide or show a comment",
        Edit::State { open: true, .. } => "Reopen",
        Edit::State { open: false, .. } => "Close",
        Edit::Title { .. } => "Change the title",
        Edit::Merge { .. } | Edit::MergeAsync { .. } => "Merge",
        Edit::AutoMerge { .. } | Edit::Queue { .. } => "Merge when ready",
        Edit::React { .. } => "Reaction",
        Edit::Labels { .. } | Edit::Relabel { .. } => "Change labels",
        Edit::Assignees { .. } => "Change assignees",
        Edit::Reviewers { .. } | Edit::AskCopilot { .. } => "Ask for a review",
        Edit::Milestone { .. } => "Change the milestone",
        Edit::Suggest(_) | Edit::SuggestAll { .. } => "Commit suggestions",
        Edit::Viewed { .. } => "Mark a file as viewed",
        Edit::Resolve { .. } => "Resolve or reopen a conversation",
        Edit::Tick(_) => "Tick a task",
        _ => "Change",
    }
}

struct Row {
    entry: OutboxEntry,
    told: Told,
    title: Option<String>,
    words: Option<String>,
    /// Who wrote something in the thread since, and what.
    since: Vec<(String, String)>,
}

pub struct WaitingPage {
    rows: Vec<Row>,
    editing: Option<(i64, Entity<TextareaState>)>,
    /// The entry that is about to be thrown away.
    confirming: Option<i64>,
    /// Threads whose news were asked for since GitHub could be reached.
    asked: HashMap<String, u64>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl WaitingPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            let ours = match change {
                Change::Outbox(_) | Change::Accounts | Change::Status(_) => true,
                Change::Page(_, key) => this.asked.contains_key(key),
                _ => false,
            };
            if ours {
                this.reload(cx);
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            rows: vec![],
            editing: None,
            confirming: None,
            asked: HashMap::new(),
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &App) {
        let hub = hub(cx).read(cx);
        let entries = hub.store.outbox(None).unwrap_or_default();
        let row = |entry: OutboxEntry| {
            let action = serde_json::from_str::<Action>(&entry.action).ok();
            let nobody = || Told { what: "A change of a newer Oxel", place: String::new(), route: None, thread: None };
            let told = action.as_ref().map_or_else(nobody, tell);
            let words = action.as_ref().and_then(Action::words).filter(|w| !w.trim().is_empty()).map(String::from);
            let mut row = Row { told, title: None, words, since: vec![], entry };
            if let Some((repo, number)) = &row.told.thread {
                let account = row.entry.account;
                let issue = hub.store.page_as::<Issue>(account, &wants::issue(repo, *number).key()).ok().flatten();
                row.title = issue.map(|issue| issue.title);
                if row.entry.state == OutboxState::Held {
                    let timeline = wants::timeline(repo, *number);
                    // Asked once per connection, so what is read here is from after it came back.
                    let offline = hub.engine.status(account).offline_since;
                    if offline.is_some() {
                        self.asked.insert(timeline.key(), 0);
                    } else if self.asked.insert(timeline.key(), 1) != Some(1) {
                        hub.engine.want(account, timeline.clone(), Priority::Now, 15);
                    }
                    let events: Vec<TimelineEvent> =
                        hub.store.list(account, &timeline.key()).ok().flatten().unwrap_or_default();
                    let me = hub.account(account).map(|a| a.login.clone()).unwrap_or_default();
                    row.since = since(&events, row.entry.created_at, &me);
                }
            }
            row
        };
        self.rows = entries.into_iter().filter(|e| hub.account(e.account).is_some()).map(row).collect();
        let there = |id: i64| self.rows.iter().any(|row| row.entry.id == id && row.entry.state != OutboxState::Sending);
        self.editing.take_if(|(id, _)| !there(*id));
        self.confirming.take_if(|id| !there(*id));
    }

    fn row(&self, row: &Row, last: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let entry = &row.entry;
        let id = entry.id as u64;
        let offline = hub(cx).read(cx).engine.status(entry.account).offline_since.is_some();
        let (icon, tint, state) = match entry.state {
            OutboxState::Held => (Octicon::Clock, p.fg_attention, "Waits for your OK".to_string()),
            OutboxState::Waiting if offline => (Octicon::Clock, p.fg_muted, "Goes out when GitHub is back".into()),
            OutboxState::Waiting | OutboxState::Sending => (Octicon::Clock, p.fg_muted, "On its way".into()),
            OutboxState::Failed => {
                let why = crate::refused::why(entry.error.as_deref().unwrap_or_default());
                (Octicon::Alert, p.fg_danger, format!("Not sent: {why}"))
            }
        };
        let small = |text: String| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let place = div().id(("place", id)).min_w_0().truncate().child(match &row.title {
            Some(title) => format!("{title} · {}", row.told.place),
            None => row.told.place.clone(),
        });
        let place = match row.told.route.clone() {
            None => place,
            Some(route) => {
                let account = entry.account;
                place
                    .role(Role::Link)
                    .aria_label(row.told.place.clone())
                    .cursor_pointer()
                    .text_color(color(p.fg_accent))
                    .hover(|s| s.underline())
                    .on_click(move |e, _, cx| {
                        let (route, background) = (route.clone(), e.modifiers().secondary(cx));
                        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
                    })
            }
        };
        let when = time::ago_unix(entry.created_at as i64, time::now());
        let editing = self.editing.as_ref().filter(|(id, _)| *id == entry.id).map(|(_, text)| text.clone());
        let news = (!row.since.is_empty()).then(|| {
            let shown = row.since.iter().rev().take(3).rev();
            vstack(4.)
                .p(px(8.))
                .rounded(px(6.))
                .bg(color(p.bg_attention_muted))
                .text_size(px(12.))
                .child(strong(match row.since.len() {
                    1 => "One comment came since you wrote this".to_string(),
                    n => format!("{n} comments came since you wrote this"),
                }))
                .children(shown.map(|(who, text)| {
                    div().min_w_0().truncate().child(format!("{who}: {}", crate::bits::one_line(&cut(text, 1))))
                }))
        });
        let words = row.words.as_ref().filter(|_| editing.is_none()).map(|text| {
            div()
                .p(px(8.))
                .rounded(px(6.))
                .bg(color(p.bg_muted))
                .text_size(px(13.))
                .line_height(px(20.))
                .child(cut(text, LINES))
        });
        let buttons = self.buttons(row, editing.is_some(), offline, cx);
        vstack(8.)
            .p(px(16.))
            .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(
                hstack(8.)
                    .min_w_0()
                    .child(octicon(icon, tint))
                    .child(strong(row.told.what))
                    .child(place)
                    .child(div().flex_1())
                    .child(small(when).flex_none()),
            )
            .children(editing.map(|text| Textarea::new(&text).aria_label("Text")))
            .children(words)
            .children(news)
            .child(hstack(8.).child(small(state).flex_1().min_w_0()).child(buttons))
            .into_any_element()
    }

    fn buttons(&self, row: &Row, editing: bool, offline: bool, cx: &mut Context<Self>) -> Div {
        let (id, state) = (row.entry.id, row.entry.state);
        let key = id as u64;
        let all = hstack(6.).flex_none();
        if state == OutboxState::Sending {
            return all;
        }
        if editing {
            let entry = row.entry.clone();
            return all
                .child(Button::new(("cancel", key)).small().label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                    this.editing = None;
                    cx.notify();
                })))
                .child(Button::new(("save", key)).small().primary().label("Save").on_click(cx.listener(
                    move |this, _, _, cx| {
                        let Some((_, text)) = &this.editing else { return };
                        let text = text.read(cx).value().to_string();
                        if !text.trim().is_empty() && hub(cx).read(cx).engine.rewrite(&entry, &text).is_ok() {
                            this.editing = None;
                        }
                        cx.notify();
                    },
                )));
        }
        if self.confirming == Some(id) {
            let entry = row.entry.clone();
            return all
                .child(Button::new(("keep", key)).small().label("Keep").on_click(cx.listener(|this, _, _, cx| {
                    this.confirming = None;
                    cx.notify();
                })))
                .child(Button::new(("away", key)).small().danger().label("Throw away").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.confirming = None;
                        let _ = hub(cx).read(cx).engine.withdraw(&entry);
                        cx.notify();
                    },
                )));
        }
        let (words, entry) = (row.words.clone(), row.entry.clone());
        all.children(words.map(|words| {
            Button::new(("edit", key)).small().label("Edit").on_click(cx.listener(move |this, _, window, cx| {
                let text = words.clone();
                let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12).default_value(text));
                this.editing = Some((id, field));
                cx.notify();
            }))
        }))
        .child(Button::new(("take-back", key)).small().label("Take back…").on_click(cx.listener(
            move |this, _, _, cx| {
                this.confirming = Some(id);
                cx.notify();
            },
        )))
        .when(matches!(state, OutboxState::Held | OutboxState::Failed), |d| {
            let label = if state == OutboxState::Held { "Send" } else { "Try again" };
            let button = Button::new(("send", key)).small().primary().label(label);
            let button = ui::Disableable::disabled(button, offline);
            let button = if offline { button.tooltip("GitHub can't be reached") } else { button };
            d.child(button.on_click(move |_, _, cx| send(&entry, cx)))
        })
    }
}

fn send(entry: &OutboxEntry, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    let _ = if entry.state == OutboxState::Held { engine.release(entry) } else { engine.retry(entry) };
}

/// Comments and reviews of others from after `at`.
fn since(events: &[TimelineEvent], at: u64, me: &str) -> Vec<(String, String)> {
    let new = |event: &&TimelineEvent| {
        let when = event.submitted_at.as_deref().or(event.created_at.as_deref()).and_then(time::parse);
        matches!(event.event.as_str(), "commented" | "reviewed") && when.is_some_and(|when| when > at as i64)
    };
    let read = |event: &TimelineEvent| {
        let who = event.user.as_ref().or(event.actor.as_ref())?.login.clone();
        let text = event.body.clone().filter(|text| !text.trim().is_empty())?;
        (who != me).then_some((who, text))
    };
    events.iter().filter(new).filter_map(read).collect()
}

fn cut(text: &str, lines: usize) -> String {
    let mut all = text.trim().lines();
    let kept: Vec<&str> = all.by_ref().take(lines).collect();
    let more = if all.next().is_some() { "\n…" } else { "" };
    kept.join("\n") + more
}

impl Focusable for WaitingPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for WaitingPage {
    fn title(&self, _: &App) -> SharedString {
        "Waiting to be sent".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Clock, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Waiting)
    }
}

impl Render for WaitingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let count = self.rows.len();
        let online = |row: &&Row| {
            row.entry.state == OutboxState::Held
                && hub(cx).read(cx).engine.status(row.entry.account).offline_since.is_none()
        };
        let ready: Vec<OutboxEntry> = self.rows.iter().filter(online).map(|row| row.entry.clone()).collect();
        let rows: Vec<_> = self.rows.iter().enumerate().map(|(i, row)| self.row(row, i + 1 == count, cx)).collect();
        let body = match count {
            0 => vstack(10.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .text_color(color(p.fg_muted))
                .child("Nothing is waiting. What you change while offline shows up here.")
                .into_any_element(),
            _ => div()
                .id("waiting-rows")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(rows)
                .into_any_element(),
        };
        let height = if count == 0 { crate::bits::EMPTY_LIST } else { f32::MAX / 4. };
        div().id("waiting-page").track_focus(&self.focus).size_full().bg(color(p.bg_default)).child(
            page_column(window)
                .h_full()
                .py(px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    hstack(12.)
                        .flex_none()
                        .child(octicon(Octicon::Clock, p.fg_muted).size(px(20.)))
                        .child(heading("Waiting to be sent"))
                        .when(count > 0, |d| d.child(counter(count, &p)))
                        .child(div().flex_1())
                        .when(ready.len() > 1, |d| {
                            d.child(Button::new("send-all").primary().label("Send all").on_click(move |_, _, cx| {
                                ready.iter().for_each(|entry| send(entry, cx));
                            }))
                        }),
                )
                .child(list_box(height, &p).child(body)),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn comment(body: &str) -> String {
        serde_json::to_string(&Action::edit("acme/rocket", 7, Edit::Comment { body: body.into() })).unwrap()
    }

    #[test]
    fn only_later_words_of_others_count() {
        let event = |what: &str, who: &str, at: &str| TimelineEvent {
            event: what.into(),
            user: Some(github::models::User { login: who.into(), ..Default::default() }),
            created_at: Some(at.into()),
            body: Some("Hi".into()),
            ..Default::default()
        };
        let events = [
            event("commented", "ben", "2026-01-01T00:00:00Z"),
            event("commented", "ana", "2026-01-03T00:00:00Z"),
            event("labeled", "ben", "2026-01-03T00:00:00Z"),
            event("commented", "ben", "2026-01-03T00:00:00Z"),
        ];
        let at = time::parse("2026-01-02T00:00:00Z").unwrap() as u64;
        assert_eq!(since(&events, at, "ana"), [("ben".into(), "Hi".into())]);
    }

    #[test]
    fn long_texts_are_cut() {
        assert_eq!(cut("a\nb\nc", 2), "a\nb\n…");
        assert_eq!(cut(" a\nb ", 2), "a\nb");
    }

    #[gpui_kit::test]
    fn what_waits_can_change_go_out_and_be_thrown_away(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let store = cx.update(|cx| hub(cx).read(cx).store.clone());
        store.queue_held(1, &comment("first")).unwrap();
        store.queue_held(1, &comment("second")).unwrap();
        let page = crate::code::testing::Opened::new(cx, |_, cx| WaitingPage::new(cx));
        cx.run_until_parked();
        page.update(cx, |this, _, cx| {
            assert_eq!(this.rows.len(), 2);
            let row = &this.rows[0];
            assert_eq!((row.told.what, row.told.place.as_str()), ("Comment", "acme/rocket#7"));
            let engine = hub(cx).read(cx).engine.clone();
            assert!(engine.rewrite(&row.entry, "better").unwrap());
            engine.withdraw(&this.rows[1].entry).unwrap();
        });
        cx.run_until_parked();
        page.update(cx, |this, _, cx| {
            assert_eq!(this.rows.iter().map(|r| r.words.as_deref()).collect::<Vec<_>>(), [Some("better")]);
            send(&this.rows[0].entry.clone(), cx);
        });
        assert_eq!(store.outbox(None).unwrap()[0].state, OutboxState::Waiting);
    }
}
