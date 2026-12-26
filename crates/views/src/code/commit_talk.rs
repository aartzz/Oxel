//! What a commit page has besides the change: comments on it and on its lines, its pull requests, the tags that
//! have it, and what a clone can do with it.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use github::{activity::CommitComment, models::PullRequest};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::{OutboxEntry, OutboxState};
use sync::{
    Action,
    commit_talk::{self as wants, CommitTalk},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Octicon, PopupMenuItem, WindowExt, color, menu_item,
    octicon, time,
};

use super::{commit::CommitPage, short_sha};
use crate::{
    Route,
    bits::{face, gutter, hstack, leads_to, login, page_room, vstack},
    document::{Draw, Fold, OnFold},
    editor::{EditorEvent, MarkdownEditor},
    hub,
    patch::{Place, Talk},
    refused,
    thread::REACTIONS,
};

const FOREVER: u64 = u64::MAX;

/// What the field between the lines is for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Writing {
    Line(Place),
    Change(u64),
}

pub(super) struct Talking {
    comments: Vec<CommitComment>,
    /// The comments as GitHub draws them, by the page they came from.
    drawn: HashMap<String, Vec<Block>>,
    folds: HashSet<Fold>,
    pulls: Vec<PullRequest>,
    /// Whether the default branch has this commit.
    contained: Option<bool>,
    /// From the clone, `None` until it was asked.
    tags: Option<Vec<String>>,
    composer: Entity<MarkdownEditor>,
    writing: Option<(Writing, Entity<MarkdownEditor>)>,
    save: Option<Task<()>>,
    refused: Vec<(OutboxEntry, String)>,
    /// Why git didn't do what a menu asked for.
    failed: Option<String>,
}

impl Talking {
    pub(super) fn new(account: u64, repo: &str, window: &mut Window, cx: &mut Context<CommitPage>) -> Self {
        let repo = repo.to_string();
        let composer =
            cx.new(|cx| MarkdownEditor::new(account, repo, "Comment on this commit", "", (4, 16), window, cx));
        Self {
            comments: vec![],
            drawn: HashMap::new(),
            folds: HashSet::new(),
            pulls: vec![],
            contained: None,
            tags: None,
            composer,
            writing: None,
            save: None,
            refused: vec![],
            failed: None,
        }
    }
}

/// Changes to this commit's comments that GitHub refused.
fn refused_talk(account: u64, on: (&str, &str), cx: &App) -> Vec<(OutboxEntry, String)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    let failed = entries.into_iter().filter(|entry| entry.state == OutboxState::Failed);
    let ours = failed.filter_map(|entry| {
        let Action::CommitTalk { repo, sha, change } = serde_json::from_str(&entry.action).ok()? else { return None };
        let words = match change {
            CommitTalk::Add { .. } => "Comment not sent",
            CommitTalk::Change { .. } => "Comment not changed",
            CommitTalk::Delete { .. } => "Comment not deleted",
            CommitTalk::React { .. } => "Reaction not sent",
        };
        ((&*repo, &*sha) == on).then(|| (entry, words.to_string()))
    });
    ours.collect()
}

impl CommitPage {
    /// The whole id, once it is known. An address can have a short one.
    fn full_sha(&self) -> Option<String> {
        self.commit.as_ref().map(|c| c.sha.clone())
    }

    fn draft_key(&self, sha: &str) -> String {
        format!("commit-comment:{}:{}@{sha}", self.account, self.repo)
    }

    pub(super) fn connect_talk(&mut self, cx: &mut Context<Self>) {
        cx.subscribe(&self.talk.composer, |this, _, event: &EditorEvent, cx| {
            let EditorEvent::Change = event;
            this.talk.save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(350)).await;
                let _ = this.update(cx, |this, cx| this.keep_draft(cx));
            }));
            this.redraw_talk(cx);
        })
        .detach();
        let (draw, add) = (cx.weak_entity(), cx.weak_entity());
        let talk = Talk {
            draw: Rc::new(move |place, order, window, cx| {
                let drawn = draw.update(cx, |this, cx| match place {
                    Some(place) => this.below_line(place, order, window, cx),
                    None => this.below_files(order, window, cx),
                });
                drawn.unwrap_or_else(|_| div().into_any_element())
            }),
            add: Rc::new(move |place, window, cx| {
                let _ = add.update(cx, |this, cx| this.write(Writing::Line(place), String::new(), window, cx));
            }),
        };
        self.patches.update(cx, |patches, _| patches.set_talk(talk));
    }

    fn keep_draft(&self, cx: &App) {
        let Some(sha) = self.full_sha() else { return };
        let (store, key) = (&hub(cx).read(cx).store, self.draft_key(&sha));
        let text = self.talk.composer.read(cx).value(cx);
        let _ = if text.trim().is_empty() {
            store.forget_setting(&key)
        } else {
            store.set_setting(&key, &text.to_string())
        };
    }

    pub(super) fn ask_talk(&mut self, max_age: u64, cx: &App) {
        let Some(sha) = self.full_sha() else { return };
        self.want(wants::comments(&self.repo, &sha), max_age, cx);
        self.want(wants::pulls(&self.repo, &sha), max_age, cx);
        if let Some(base) = self.repo_info.as_ref().map(|r| r.default_branch.clone()).filter(|b| !b.is_empty()) {
            self.want(wants::contained(&self.repo, &base, &sha), max_age, cx);
        }
    }

    pub(super) fn reload_talk(&mut self, cx: &mut Context<Self>) {
        let Some(sha) = self.full_sha() else { return };
        let store = hub(cx).read(cx).store.clone();
        let comments = wants::comments(&self.repo, &sha);
        let base = self.repo_info.as_ref().map(|r| r.default_branch.clone()).filter(|b| !b.is_empty());
        let contained = base.map(|base| wants::contained(&self.repo, &base, &sha));
        if !self.keys.contains(&comments.key()) || contained.as_ref().is_some_and(|c| !self.keys.contains(&c.key())) {
            // The commit or the name of the default branch has only just come.
            self.ask_talk(super::FRESH, cx);
        }
        self.talk.comments = store.list(self.account, &comments.key()).ok().flatten().unwrap_or_default();
        self.talk.pulls =
            store.page_as(self.account, &wants::pulls(&self.repo, &sha).key()).ok().flatten().unwrap_or_default();
        if let Some(want) = contained {
            let answer = store.page_as::<serde_json::Value>(self.account, &want.key()).ok().flatten();
            self.talk.contained = answer.map(|a| matches!(a["status"].as_str(), Some("behind" | "identical")));
        }
        let bodies: HashSet<String> = self.talk.comments.iter().map(|c| c.body.clone()).collect();
        for text in bodies {
            let want = sync::Want::Markdown { repo: self.repo.clone(), text };
            let key = want.key();
            if self.talk.drawn.contains_key(&key) {
                continue;
            }
            match store.page(self.account, &key).ok().flatten() {
                Some(page) => drop(self.talk.drawn.insert(key, render::html::parse(&page.body))),
                None if !self.keys.contains(&key) => self.want(want, FOREVER, cx),
                None => {}
            }
        }
        let people = self.talk.comments.iter().filter_map(|c| c.user.clone());
        let mut people: Vec<_> = people.chain(self.commit.as_ref().and_then(|c| c.author.clone())).collect();
        people.sort_by(|a, b| a.login.cmp(&b.login));
        people.dedup_by(|a, b| a.login == b.login);
        self.talk.composer.update(cx, |editor, _| editor.set_people(people));
        self.talk.refused = refused_talk(self.account, (&self.repo, &sha), cx);
        self.find_tags(&sha, cx);
        self.redraw_talk(cx);
    }

    fn find_tags(&mut self, sha: &str, cx: &mut Context<Self>) {
        let Some(path) = hub(cx).read(cx).clone_of(&self.repo).map(|c| c.path.clone()) else { return };
        if self.talk.tags.is_some() {
            return;
        }
        self.talk.tags = Some(vec![]);
        let sha = sha.to_string();
        // A clone that never fetched this commit knows nothing about it.
        let found = cx.background_spawn(async move { git::Repo::open(path)?.tags_with(&sha) });
        cx.spawn(async move |this, cx| {
            let found = found.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.talk.tags = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn look_at_outbox(&mut self, cx: &mut Context<Self>) {
        let Some(sha) = self.full_sha() else { return };
        self.talk.refused = refused_talk(self.account, (&self.repo, &sha), cx);
        cx.notify();
    }

    /// Heights in the diff's list only change when it is told.
    fn redraw_talk(&mut self, cx: &mut Context<Self>) {
        let mut noted: HashSet<Place> =
            self.talk.comments.iter().filter_map(|c| Some((c.path.clone()?, c.position?))).collect();
        if let Some((Writing::Line(place), _)) = &self.talk.writing {
            noted.insert(place.clone());
        }
        self.patches.update(cx, |patches, cx| patches.set_noted(noted, cx));
        cx.notify();
    }

    fn talk_act(&self, change: CommitTalk, cx: &App) -> bool {
        let Some(sha) = self.full_sha() else { return false };
        let action = Action::CommitTalk { repo: self.repo.clone(), sha, change };
        hub(cx).read(cx).engine.act(self.account, action).is_ok()
    }

    fn write(&mut self, writing: Writing, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((open, editor)) = &self.talk.writing {
            // Nothing that was typed goes away because of a click on another line.
            if *open == writing || !editor.read(cx).value(cx).trim().is_empty() {
                return editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
        }
        let (account, repo) = (self.account, self.repo.clone());
        let editor = cx.new(|cx| MarkdownEditor::new(account, repo, "Leave a comment", text, (3, 12), window, cx));
        cx.subscribe(&editor, |this, _, _: &EditorEvent, cx| this.redraw_talk(cx)).detach();
        self.talk.writing = Some((writing, editor.clone()));
        self.redraw_talk(cx);
        window.defer(cx, move |window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    }

    fn send_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.talk.composer.read(cx).value(cx).trim().to_string();
        if body.is_empty() || !self.talk_act(CommitTalk::Add { body, at: None }, cx) {
            return;
        }
        self.talk.composer.update(cx, |editor, cx| editor.set_value("", window, cx));
        self.keep_draft(cx);
        self.redraw_talk(cx);
    }

    fn send_writing(&mut self, cx: &mut Context<Self>) {
        let Some((writing, editor)) = &self.talk.writing else { return };
        let body = editor.read(cx).value(cx).trim().to_string();
        let change = match writing {
            Writing::Line(place) => CommitTalk::Add { body: body.clone(), at: Some(place.clone()) },
            Writing::Change(comment) => CommitTalk::Change { comment: *comment, body: body.clone() },
        };
        if !body.is_empty() && self.talk_act(change, cx) {
            self.talk.writing = None;
            self.redraw_talk(cx);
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

    fn ask_to_delete(&self, comment: u64, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this comment?")
                .description("This can't be undone.")
                .show_cancel(true)
                .ok_text("Delete comment")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.talk_act(CommitTalk::Delete { comment }, cx));
                    true
                })
        });
    }

    fn field(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (writing, editor) = self.talk.writing.as_ref()?;
        let empty = editor.read(cx).value(cx).trim().is_empty();
        let send = if matches!(writing, Writing::Change(_)) { "Save" } else { "Comment" };
        let cancel = Button::new("cancel-writing").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
            this.talk.writing = None;
            this.redraw_talk(cx);
        }));
        let send = Button::new("send-writing").primary().label(send).disabled(empty);
        let send = send.on_click(cx.listener(|this, _, _, cx| this.send_writing(cx)));
        let buttons = hstack(8.).justify_end().child(cancel).child(send);
        let width = page_room(window).min(780.);
        Some(vstack(8.).max_w(px(width)).child(editor.clone()).child(buttons).into_any_element())
    }

    fn card(&self, c: usize, order: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let comment = &self.talk.comments[c];
        let id = comment.id;
        if self.talk.writing.as_ref().is_some_and(|(w, _)| *w == Writing::Change(id)) {
            return self.field(window, cx).unwrap_or_else(|| div().into_any_element());
        }
        let user = comment.user.clone().unwrap_or_default();
        let mine = user.id == self.account;
        let when = if id == 0 { "Sending…".to_string() } else { time::ago(&comment.created_at, time::now()) };
        let key = sync::Want::Markdown { repo: self.repo.clone(), text: comment.body.clone() }.key();
        let text: Vec<AnyElement> = match self.talk.drawn.get(&key) {
            Some(blocks) => {
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.talk.folds.remove(&fold) {
                            this.talk.folds.insert(fold);
                        }
                        this.redraw_talk(cx);
                    });
                });
                let width = (page_room(window).min(780.) - 34.).max(200.);
                let mut draw = Draw::new(self.account, c as u64, &self.talk.folds, on_fold, width)
                    .autolinks(crate::autolink::of(self.account, &self.repo, cx))
                    .at(0, order);
                draw.blocks(blocks, false, Some(window), cx)
            }
            None => comment.body.lines().map(|line| div().child(line.to_string()).into_any_element()).collect(),
        };
        let view = cx.weak_entity();
        let react = Button::new(("react", id)).ghost().small().icon(Octicon::Smiley).tooltip("Add a reaction");
        let react = react.dropdown_menu(move |menu, _, _| {
            REACTIONS.iter().fold(menu, |menu, (content, emoji, _)| {
                let view = view.clone();
                menu.item(PopupMenuItem::new(*emoji).on_click(move |_, _, cx| {
                    let change = CommitTalk::React { comment: id, content: (*content).into() };
                    let _ = view.update(cx, |this, cx| this.talk_act(change, cx));
                }))
            })
        });
        let (view, source, url) = (cx.weak_entity(), comment.body.clone(), comment.html_url.clone());
        let more = Button::new(("more-comment", id)).ghost().small().icon(Octicon::KebabHorizontal).tooltip("More");
        let more = more.dropdown_menu(move |menu, _, _| {
            let url = url.clone();
            let menu = menu.item(
                PopupMenuItem::new("Copy link")
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))),
            );
            if !mine {
                return menu;
            }
            let (edit, delete, source) = (view.clone(), view.clone(), source.clone());
            menu.separator()
                .item(PopupMenuItem::new("Edit").on_click(move |_, window, cx| {
                    let _ = edit.update(cx, |this, cx| this.write(Writing::Change(id), source.clone(), window, cx));
                }))
                .item(PopupMenuItem::new("Delete").danger().on_click(move |_, window, cx| {
                    let _ = delete.update(cx, |this, cx| this.ask_to_delete(id, window, cx));
                }))
        });
        let given = REACTIONS.iter().filter_map(|(_, emoji, count)| {
            let n = count(&comment.reactions);
            (n > 0).then(|| {
                hstack(4.)
                    .h(px(26.))
                    .px(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(color(p.border_default))
                    .text_size(px(12.))
                    .child(format!("{emoji} {n}"))
            })
        });
        let given: Vec<_> = given.collect();
        vstack(0.)
            .max_w(px(page_room(window).min(780.)))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .child(
                hstack(8.)
                    .h(px(40.))
                    .px(px(12.))
                    .rounded_t(px(6.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(face(self.account, &user, 20., cx))
                    .child(login(self.account, &user.login))
                    .child(div().flex_1().text_color(color(p.fg_muted)).child(when))
                    .when(id != 0, |d| d.child(react).child(more)),
            )
            .child(div().p(px(16.)).children(text))
            .when(!given.is_empty(), |d| d.child(hstack(6.).flex_wrap().px(px(16.)).pb(px(12.)).children(given)))
            .into_any_element()
    }

    fn below_line(&mut self, place: &Place, order: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let here = |c: &CommitComment| c.path.as_ref() == Some(&place.0) && c.position == Some(place.1);
        let here: Vec<usize> = (0..self.talk.comments.len()).filter(|&c| here(&self.talk.comments[c])).collect();
        let cards: Vec<_> =
            here.into_iter().enumerate().map(|(n, c)| self.card(c, order + ((n as u64) << 10), window, cx)).collect();
        let writes = self.talk.writing.as_ref().is_some_and(|(w, _)| *w == Writing::Line(place.clone()));
        let field = if writes { self.field(window, cx) } else { None };
        let look = cx.look().clone();
        vstack(12.)
            .font_family(look.ui_font)
            .text_size(look.text_size)
            .children(cards)
            .children(field)
            .into_any_element()
    }

    fn below_files(&mut self, order: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        // Comments on lines that this diff doesn't show, such as those of a file that is too large, go here too.
        let on_line = |c: &CommitComment| c.path.is_some() && c.position.is_some();
        let general: Vec<usize> = (0..self.talk.comments.len()).filter(|&c| !on_line(&self.talk.comments[c])).collect();
        let cards: Vec<_> = general
            .into_iter()
            .enumerate()
            .map(|(n, c)| self.card(c, order + ((n as u64 + 1) << 10), window, cx))
            .collect();
        let words = match self.talk.comments.len() {
            0 => "No comments yet".to_string(),
            1 => "1 comment".into(),
            n => format!("{n} comments"),
        };
        let empty = self.talk.composer.read(cx).value(cx).trim().is_empty();
        let send = Button::new("send-comment").primary().label("Comment on this commit").disabled(empty);
        let send = send.on_click(cx.listener(|this, _, window, cx| this.send_composer(window, cx)));
        vstack(16.)
            .pt(px(24.))
            .pb(px(48.))
            .child(
                hstack(8.)
                    .child(octicon(Octicon::Comment, p.fg_muted))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(words)),
            )
            .children(cards)
            .child(
                vstack(8.)
                    .max_w(px(page_room(window).min(780.)))
                    .child(self.talk.composer.clone())
                    .child(hstack(8.).justify_end().child(send)),
            )
            .into_any_element()
    }

    /// The pull requests and tags that have this commit, or that the default branch doesn't.
    pub(super) fn whereabouts(&self, cx: &App) -> Option<Div> {
        let p = cx.palette();
        let pulls = self.talk.pulls.iter().map(|pull| {
            let text = format!("#{}", pull.number);
            let link = div().id(("commit-pull", pull.number)).aria_label(format!("Pull request {text}"));
            leads_to(link, self.account, Route::pull(self.repo.clone(), pull.number))
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child(text)
        });
        let pulls: Vec<_> = pulls.collect();
        let base = self.repo_info.as_ref().map(|r| r.default_branch.clone()).unwrap_or_default();
        let place = self.talk.contained.map(|yes| if yes { base.clone() } else { format!("Not on {base}") });
        let tags = self.talk.tags.clone().unwrap_or_default();
        let nothing = pulls.is_empty() && place.is_none() && tags.is_empty();
        let part = |icon| hstack(4.).child(octicon(icon, p.fg_muted));
        let shown = 3;
        let more = (tags.len() > shown).then(|| format!("+ {} more", tags.len() - shown));
        let tags = tags.into_iter().take(shown).enumerate().map(|(i, tag)| {
            let route = Route::Release { repo: self.repo.clone(), tag: tag.clone() };
            leads_to(div().id(("commit-tag", i)).aria_label(format!("Tag {tag}")), self.account, route)
                .hover(|s| s.text_color(color(p.fg_link)))
                .child(tag)
        });
        let tags: Vec<_> = tags.collect();
        (!nothing).then(|| {
            hstack(16.)
                .flex_wrap()
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .children(place.map(|name| part(Octicon::GitBranch).child(name)))
                .when(!pulls.is_empty(), |d| d.child(part(Octicon::GitPullRequest).gap(px(6.)).children(pulls)))
                .when(!tags.is_empty(), |d| d.child(part(Octicon::Tag).gap(px(8.)).children(tags).children(more)))
        })
    }

    /// Cherry-pick and revert, for a repository that is on this Mac.
    pub(super) fn clone_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let clone = hub(cx).read(cx).clone_of(&self.repo)?;
        let (path, branch) = (clone.path.clone(), clone.branch.clone().unwrap_or("the current commit".into()));
        let sha = self.full_sha()?;
        let view = cx.weak_entity();
        let button =
            Button::new("commit-in-clone").small().icon(Octicon::KebabHorizontal).tooltip(ui::mac!("On this Mac"));
        let menu = button.accessibility_label(ui::mac!("On this Mac")).dropdown_menu(move |menu, _, _| {
            let act = |revert: bool| {
                let (view, path, sha) = (view.clone(), path.clone(), sha.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let (path, sha) = (path.clone(), sha.clone());
                    let _ = view.update(cx, |this, cx| this.run_in_clone(revert, path, sha, cx));
                }
            };
            menu.label(format!("In the clone, on {branch}"))
                .item(menu_item("Cherry-pick", Octicon::GitPullRequest).on_click(act(false)))
                .item(menu_item("Revert", Octicon::History).on_click(act(true)))
        });
        Some(menu.into_any_element())
    }

    fn run_in_clone(&mut self, revert: bool, path: std::path::PathBuf, sha: String, cx: &mut Context<Self>) {
        self.talk.failed = None;
        let there = path.clone();
        let done = cx.background_spawn(async move {
            let repo = git::Repo::open(&there)?;
            let done = if revert { repo.revert(&sha) } else { repo.cherry_pick(&[&sha]) };
            // A conflict is solved on the page of the clone.
            if done.is_err() && matches!(repo.operation(), Ok(Some(_))) { Ok(()) } else { done }
        });
        let account = self.account;
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(()) => {
                    let route = Route::Local { path };
                    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
                }
                Err(why) => {
                    let what = if revert { "revert" } else { "cherry-pick" };
                    this.talk.failed =
                        Some(format!("Couldn't {what} {}: {why}", short_sha(&this.full_sha().unwrap_or_default())));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Changes that didn't work.
    pub(super) fn trouble(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let p = cx.palette();
        let banners = refused::banners(&self.talk.refused, cx);
        let failed = self.talk.failed.clone().map(|why| {
            hstack(8.)
                .p(px(12.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_danger_muted))
                .bg(color(p.bg_danger_muted))
                .child(octicon(Octicon::Alert, p.fg_danger))
                .child(div().flex_1().min_w_0().child(why))
        });
        (banners.is_some() || failed.is_some())
            .then(|| vstack(8.).flex_none().mx(gutter(window)).mt(px(12.)).children(banners).children(failed))
    }
}
