//! Page for starting a new discussion (`Route::NewDiscussion`).

use std::time::Duration;

use github::discussions::{About, Category};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::{Change, OutboxState};
use sync::{
    Action, Created, Priority,
    discussions::{self as wants, DiscussionChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Spinner, color, octicon,
};

use super::{FRESH, emoji_tile};
use crate::{
    How, Page, Route,
    bits::{heading, hstack, page_column, strong, subheading, vstack},
    create::Submit,
    editor::{EditorEvent, MarkdownEditor},
    hub,
    leave::{Gap, outside},
};

const FORM_WIDTH: f32 = 780.;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DiscussionDraft {
    title: String,
    body: String,
}

fn draft_key(account: u64, repo: &str, category: &str) -> String {
    format!("new-discussion:{account}:{repo}:{category}")
}

fn offered(about: &About) -> impl Iterator<Item = &Category> {
    about.discussion_categories.iter().filter(|c| c.slug != "announcements" || about.can_write())
}

pub struct NewDiscussionPage {
    account: u64,
    repo: String,
    category: String,
    key: String,
    about: Option<About>,
    title: Entity<InputState>,
    body: Entity<MarkdownEditor>,
    pending_id: Option<u64>,
    error: Option<String>,
    save_draft: Option<Task<()>>,
    focus: FocusHandle,
}

impl NewDiscussionPage {
    pub fn new(account: u64, repo: String, category: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub_ent = hub(cx).clone();
        let draft: DiscussionDraft = if category.is_empty() {
            DiscussionDraft::default()
        } else {
            hub_ent.read(cx).store.setting(&draft_key(account, &repo, &category)).ok().flatten().unwrap_or_default()
        };

        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Title").default_value(draft.title));
        cx.subscribe(&title, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.keep_draft(cx);
                cx.notify();
            }
        })
        .detach();

        let body = cx
            .new(|cx| MarkdownEditor::new(account, repo.clone(), "Add a description", draft.body, (8, 28), window, cx));
        cx.subscribe(&body, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::Change) {
                this.keep_draft(cx);
                cx.notify();
            }
        })
        .detach();

        let key = wants::about(&repo).key();
        cx.subscribe(&hub_ent, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && *key == this.key => this.load(None, cx),
            Change::Outbox(acc) if *acc == this.account => this.check_outbox(cx),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            category,
            key,
            about: None,
            title,
            body,
            pending_id: None,
            error: None,
            save_draft: None,
            focus: cx.focus_handle(),
        };
        this.load(Some(FRESH), cx);
        this
    }

    fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let want = wants::about(&self.repo);
        if let Some(max_age) = max_age {
            hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, max_age);
        }
        let answer = hub(cx).read(cx).saved::<Value>(self.account, &want);
        self.about = answer.and_then(|a| About::read(&a));
        cx.notify();
    }

    fn chosen<'a>(&self, about: &'a About) -> Option<&'a Category> {
        if self.category.is_empty() || self.category == "polls" {
            return None;
        }
        offered(about).find(|c| c.slug == self.category)
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        if self.category.is_empty() {
            return;
        }
        self.save_draft = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = this.update(cx, |this, cx| {
                let draft = DiscussionDraft {
                    title: this.title.read(cx).value().to_string(),
                    body: this.body.read(cx).value(cx).to_string(),
                };
                let key = draft_key(this.account, &this.repo, &this.category);
                let _ = hub(cx).read(cx).store.set_setting(&key, &draft);
            });
        }));
    }

    fn clear_draft(&mut self, cx: &App) {
        self.save_draft = None;
        if !self.category.is_empty() {
            let key = draft_key(self.account, &self.repo, &self.category);
            let _ = hub(cx).read(cx).store.set_setting(&key, &DiscussionDraft::default());
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.pending_id.is_some() {
            return;
        }
        let Some(about) = &self.about else { return };
        let Some(cat) = self.chosen(about) else { return };
        let title = self.title.read(cx).value().trim().to_string();
        let body = self.body.read(cx).value(cx).to_string();
        if title.is_empty() || body.trim().is_empty() {
            return;
        }
        let change = DiscussionChange::New { repository: about.id.clone(), category: cat.id.clone(), title, body };
        let action = Action::Discussion { repo: self.repo.clone(), number: 0, change };
        match hub(cx).read(cx).engine.create(self.account, action) {
            Ok(id) => {
                self.pending_id = Some(id);
                self.error = None;
                cx.notify();
            }
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn check_outbox(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.pending_id else { return };
        let hub_ent = hub(cx).clone();
        let store = hub_ent.read(cx).store.clone();
        if let Ok(Some(created)) = store.setting::<Created>(&format!("created:{id}")) {
            self.pending_id = None;
            self.error = None;
            self.clear_draft(cx);
            let route = Route::Discussion { repo: created.repo, number: created.number };
            let account = self.account;
            hub_ent.update(cx, |h, cx| h.open_as(How::Replace, account, route, cx));
            return;
        }
        if let Ok(entries) = store.outbox(Some(self.account))
            && let Some(entry) = entries.into_iter().find(|e| e.id == id as i64 && e.state == OutboxState::Failed)
        {
            self.pending_id = None;
            self.error = Some(entry.error.clone().unwrap_or_else(|| "GitHub refused to start this discussion.".into()));
            let _ = hub_ent.read(cx).engine.take_back(&entry);
            cx.notify();
        }
    }

    fn chooser(&self, about: &About, cx: &App) -> Div {
        let p = cx.palette();
        let rows: Vec<AnyElement> = offered(about)
            .enumerate()
            .map(|(i, cat)| {
                let action = if cat.slug == "polls" {
                    let url = format!("https://github.com/{}/discussions/new?category=polls", self.repo);
                    outside(("pick-cat", i), "Open on GitHub", Gap::Discussions, url).small()
                } else {
                    let (account, repo, slug) = (self.account, self.repo.clone(), cat.slug.clone());
                    Button::new(("pick-cat", i)).primary().small().label("Get started").on_click(move |e, _, cx| {
                        let route = Route::NewDiscussion { repo: repo.clone(), category: slug.clone() };
                        hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().secondary(cx), cx));
                    })
                };
                hstack(12.)
                    .id(("cat", i))
                    .p(px(14.))
                    .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .child(emoji_tile(&cat.emoji(), 40., p))
                    .child(vstack(2.).flex_1().min_w_0().child(strong(cat.name.clone())).children(
                        (!cat.description.is_empty()).then(|| {
                            div().text_size(px(12.)).text_color(color(p.fg_muted)).child(cat.description.clone())
                        }),
                    ))
                    .child(action)
                    .into_any_element()
            })
            .collect();
        vstack(12.).max_w(px(FORM_WIDTH)).mx_auto().child(heading("Start a new discussion")).child(
            vstack(0.)
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .overflow_hidden()
                .children(rows),
        )
    }

    fn form(&self, cat: &Category, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let empty = self.title.read(cx).value().trim().is_empty() || self.body.read(cx).value(cx).trim().is_empty();
        let submitting = self.pending_id.is_some();
        let (account, repo) = (self.account, self.repo.clone());
        let change = Button::new("change-category").small().label("Change").on_click(move |e, _, cx| {
            let route = Route::NewDiscussion { repo: repo.clone(), category: String::new() };
            hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().secondary(cx), cx));
        });
        let head =
            hstack(12.)
                .child(emoji_tile(&cat.emoji(), 40., p))
                .child(
                    vstack(2.).flex_1().min_w_0().child(subheading(cat.name.clone())).children(
                        (!cat.description.is_empty()).then(|| {
                            div().text_size(px(12.)).text_color(color(p.fg_muted)).child(cat.description.clone())
                        }),
                    ),
                )
                .child(change);
        let error_banner = self.error.as_ref().map(|err| {
            hstack(8.)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_danger_muted))
                .bg(color(p.bg_danger_muted))
                .child(octicon(Octicon::Alert, p.fg_danger))
                .child(div().flex_1().min_w_0().child(crate::refused::why(err)))
                .children(crate::refused::use_gh(self.account, err, None, cx))
        });
        vstack(12.)
            .max_w(px(FORM_WIDTH))
            .mx_auto()
            .child(head)
            .children(error_banner)
            .child(Input::new(&self.title).aria_label("Discussion title"))
            .child(self.body.clone())
            .child(
                hstack(8.).justify_end().child(
                    Button::new("start-discussion")
                        .primary()
                        .label(if submitting { "Starting…" } else { "Start discussion" })
                        .disabled(empty || submitting)
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                ),
            )
    }

    fn body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(about) = &self.about else {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.key);
            let inner = match state.error {
                Some(error) => vstack(10.)
                    .items_center()
                    .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                    .child(
                        Button::new("try-again")
                            .small()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.load(Some(0), cx))),
                    )
                    .into_any_element(),
                None => Spinner::new().into_any_element(),
            };
            return div().flex_1().py(px(80.)).flex().justify_center().child(inner).into_any_element();
        };
        if !about.has_discussions_enabled {
            let inner = vstack(4.)
                .items_center()
                .child(octicon(Octicon::CommentDiscussion, p.fg_muted).size(px(24.)))
                .child(heading("No discussions here"))
                .child(div().text_color(color(p.fg_muted)).child("This repository has discussions switched off."));
            return div().flex_1().py(px(80.)).flex().justify_center().child(inner).into_any_element();
        }
        let inner = match self.chosen(about) {
            Some(cat) => self.form(cat, cx),
            None => self.chooser(about, cx),
        };
        page_column(window).py(px(24.)).child(inner).into_any_element()
    }
}

impl Focusable for NewDiscussionPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let choosing = self.about.as_ref().and_then(|a| self.chosen(a)).is_none();
        if !choosing && self.title.read(cx).value().is_empty() {
            self.title.focus_handle(cx)
        } else {
            self.focus.clone()
        }
    }
}

impl Page for NewDiscussionPage {
    fn route(&self) -> Option<Route> {
        Some(Route::NewDiscussion { repo: self.repo.clone(), category: self.category.clone() })
    }

    fn title(&self, _: &App) -> SharedString {
        Route::NewDiscussion { repo: self.repo.clone(), category: self.category.clone() }.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · New discussion", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::CommentDiscussion, cx.palette().fg_muted)
    }
}

impl Render for NewDiscussionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("new-discussion-page")
            .key_context("CreatePage")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit(cx)))
            .child(
                div()
                    .id("new-discussion-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(self.body.read(cx).scroll())
                    .child(self.body(window, cx)),
            )
    }
}
