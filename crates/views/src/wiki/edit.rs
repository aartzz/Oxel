//! Creating or editing a wiki page (`Route::WikiEdit`).

use std::{rc::Rc, time::Duration};

use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use store::{Change, OutboxState};
use sync::{
    Action, Priority,
    wiki::{
        self as wants, Format, Index, Old, Picture, Text, WikiChange, file_name, format, is_conflict, is_free,
        is_special, slug, title,
    },
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, WindowExt, color, octicon,
};

use crate::{
    Page, Route,
    bits::{heading, hstack, page_column, vstack},
    code::state_box,
    create::Submit,
    editor::{EditorEvent, MarkdownEditor},
    hub,
    hub::How,
    refused,
    repos::{field_label, small_note, trouble},
};

/// What is in the form, kept until GitHub has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Draft {
    title: String,
    text: String,
    message: String,
    pictures: Vec<Picture>,
    /// The blob this changes. Empty for a new page.
    base: String,
}

enum Pending {
    Save { id: u64, slug: String },
    Delete { id: u64 },
}

impl Pending {
    fn id(&self) -> u64 {
        match *self {
            Self::Save { id, .. } | Self::Delete { id } => id,
        }
    }
}

pub struct WikiEditPage {
    account: u64,
    repo: String,
    /// Page name as in addresses. Empty for a new page.
    page: String,
    index_key: String,
    index: Option<Index>,
    /// File path in the wiki repository, once found in the index.
    path: Option<String>,
    /// How the page is on GitHub.
    loaded: Option<Text>,
    /// The blob our edits are based on.
    base: String,
    /// What is on GitHub now when somebody changed the page meanwhile.
    conflict: Option<Text>,
    checking_conflict: bool,
    title: Entity<InputState>,
    body: Entity<MarkdownEditor>,
    message: Entity<InputState>,
    /// The change GitHub hasn't answered yet.
    asked: Option<Pending>,
    error: Option<String>,
    says: Option<&'static str>,
    save: Option<Task<()>>,
    focus: FocusHandle,
}

fn draft_key(account: u64, repo: &str, page: &str) -> String {
    format!("wiki-draft:{account}:{repo}:{page}")
}

/// A page as the form shows it at first.
fn draft_of(page: &Text) -> Draft {
    Draft {
        title: title(&page.path),
        text: page.text.clone(),
        message: String::new(),
        pictures: vec![],
        base: page.blob.clone(),
    }
}

/// Whether the draft has anything that differs from what is on GitHub.
fn draft_differs(draft: &Draft, on_github: Option<&Text>) -> bool {
    match on_github {
        Some(page) => {
            draft.title != title(&page.path)
                || draft.text != page.text
                || !draft.message.is_empty()
                || !draft.pictures.is_empty()
        }
        None => {
            !draft.title.is_empty() || !draft.text.is_empty() || !draft.message.is_empty() || !draft.pictures.is_empty()
        }
    }
}

/// Target file path for `new_title`, keeping the old folder and file ending on rename.
fn path_for(new_title: &str, old_path: Option<&str>) -> Option<String> {
    match old_path {
        None => file_name(new_title),
        Some(old) => {
            if new_title.trim() == title(old) {
                return Some(old.to_string());
            }
            let name = file_name(new_title)?;
            let old_file = old.rsplit_once('/').map_or(old, |(_, file)| file);
            let renamed = match old_file.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
                    let base = name.strip_suffix(".md").unwrap_or(&name);
                    format!("{base}.{ext}")
                }
                _ => name,
            };
            match old.rsplit_once('/') {
                Some((dir, _)) if !dir.is_empty() => Some(format!("{dir}/{renamed}")),
                _ => Some(renamed),
            }
        }
    }
}

/// Whether `path` doesn't collide with another page in `pages`.
fn is_path_free(pages: &[String], path: &str, own: Option<&str>) -> bool {
    if own == Some(path) {
        return true;
    }
    match own {
        None => is_free(pages, path),
        Some(own) => {
            let others: Vec<String> = pages.iter().filter(|p| p.as_str() != own).cloned().collect();
            is_free(&others, path)
        }
    }
}

fn save_message(message: &str, page_title: &str, is_new: bool) -> String {
    let trimmed = message.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    let verb = if is_new { "Created" } else { "Updated" };
    format!("{verb} {page_title} (markdown)")
}

fn delete_message(page_title: &str) -> String {
    format!("Destroyed {page_title} (markdown)")
}

impl WikiEditPage {
    pub fn new(account: u64, repo: String, page: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account => this.on_page(key, window, cx),
            Change::Outbox(account) if *account == this.account => this.look(cx),
            _ => {}
        })
        .detach();

        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Page title"));
        cx.subscribe(&title_input, |this, _, event: &InputEvent, cx| this.on_input(event, cx)).detach();

        let body = cx.new(|cx| {
            let mut editor = MarkdownEditor::new(account, repo.clone(), "Write the page", "", (18, 40), window, cx);
            editor.take_wiki_pictures(vec![]);
            editor
        });
        cx.subscribe(&body, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::Change) {
                this.changed(cx);
            }
        })
        .detach();

        let message = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Write a small message here explaining this change. (Optional)")
        });
        cx.subscribe(&message, |this, _, event: &InputEvent, cx| this.on_input(event, cx)).detach();

        let index_want = wants::index(&repo);
        let index_key = index_want.key();
        // Ask for a fresh index once: new pages need it for name checks, edits to find the path.
        hub(cx).read(cx).engine.want(account, index_want, Priority::Now, 0);

        let mut this = Self {
            account,
            repo,
            page,
            index_key,
            index: None,
            path: None,
            loaded: None,
            base: String::new(),
            conflict: None,
            checking_conflict: false,
            title: title_input,
            body,
            message,
            asked: None,
            error: None,
            says: None,
            save: None,
            focus: cx.focus_handle(),
        };

        if this.is_new()
            && let Some(draft) = this.saved_draft(cx)
        {
            this.says = Some("This is your draft from the last time.");
            this.fill(draft, window, cx);
        }
        this
    }

    fn is_new(&self) -> bool {
        self.page.is_empty()
    }

    fn is_special_page(&self) -> bool {
        self.path.as_deref().is_some_and(is_special)
    }

    fn page_key(&self) -> Option<String> {
        self.path.as_deref().map(|path| wants::page(&self.repo, path, None).key())
    }

    fn saved_draft(&self, cx: &App) -> Option<Draft> {
        hub(cx)
            .read(cx)
            .store
            .setting::<Option<Draft>>(&draft_key(self.account, &self.repo, &self.page))
            .ok()
            .flatten()
            .flatten()
    }

    fn on_page(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if key == self.index_key {
            self.answered_index(cx);
        } else if self.page_key().as_deref() == Some(key) {
            self.answered_page(window, cx);
        }
    }

    fn answered_index(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let state = hub.engine.page_state(self.account, &self.index_key);
        if state.loading || state.error.is_some() {
            cx.notify();
            return;
        }
        let Some(index) = hub.store.page_as::<Index>(self.account, &self.index_key).ok().flatten() else {
            return;
        };
        if !self.is_new()
            && self.path.is_none()
            && let Some(path) = index.find(&self.page)
        {
            let path = path.to_string();
            if format(&path) != Some(Format::Other) {
                hub.engine.want(self.account, wants::page(&self.repo, &path, None), Priority::Now, 0);
            }
            self.path = Some(path);
        }
        self.index = Some(index);
        cx.notify();
    }

    fn answered_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.page_key() else { return };
        let hub = hub(cx).read(cx);
        let state = hub.engine.page_state(self.account, &key);
        if state.loading {
            cx.notify();
            return;
        }
        if state.error.is_some() {
            self.checking_conflict = false;
            cx.notify();
            return;
        }
        let Some(text) = hub.store.page_as::<Text>(self.account, &key).ok().flatten() else { return };
        if self.loaded.is_none() {
            let now = draft_of(&text);
            let draft = self.saved_draft(cx);
            match draft {
                Some(draft) if draft.base != text.blob => {
                    self.says = Some("This is your draft from the last time. The page changed since.");
                    self.base = draft.base.clone();
                    self.conflict = Some(text.clone());
                    self.loaded = Some(text);
                    self.fill(draft, window, cx);
                }
                Some(draft) => {
                    self.says = Some("This is your draft from the last time.");
                    self.base = text.blob.clone();
                    self.loaded = Some(text);
                    self.fill(draft, window, cx);
                }
                None => {
                    self.base = text.blob.clone();
                    self.loaded = Some(text);
                    self.fill(now, window, cx);
                }
            }
            cx.notify();
        } else if self.checking_conflict {
            self.checking_conflict = false;
            if text.blob != self.base {
                self.conflict = Some(text);
                self.error = None;
            }
            cx.notify();
        }
    }

    fn fill(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |field, cx| field.set_value(draft.title, window, cx));
        self.body.update(cx, |editor, cx| {
            editor.set_value(draft.text, window, cx);
            editor.take_wiki_pictures(draft.pictures);
        });
        self.message.update(cx, |field, cx| field.set_value(draft.message, window, cx));
        // Filling the fields in counts as typing.
        self.save = None;
    }

    fn on_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = this.update(cx, |this, cx| this.save_draft(cx));
        }));
        cx.notify();
    }

    fn draft(&self, cx: &App) -> Draft {
        Draft {
            title: self.title.read(cx).value().to_string(),
            text: self.body.read(cx).value(cx).to_string(),
            message: self.message.read(cx).value().to_string(),
            pictures: self.body.read(cx).wiki_pictures(cx),
            base: self.base.clone(),
        }
    }

    fn save_draft(&self, cx: &App) {
        if !self.is_new() && self.loaded.is_none() {
            return;
        }
        let draft = Some(self.draft(cx)).filter(|d| draft_differs(d, self.loaded.as_ref()));
        let _ = hub(cx).read(cx).store.set_setting(&draft_key(self.account, &self.repo, &self.page), &draft);
    }

    fn drop_draft(&mut self, cx: &App) {
        self.save = None;
        let _ = hub(cx).read(cx).store.set_setting(&draft_key(self.account, &self.repo, &self.page), &None::<Draft>);
    }

    fn leave_to(&self, route: Route, cx: &mut App) {
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.save_draft(cx);
        let route = Route::Wiki { repo: self.repo.clone(), page: self.page.clone(), rev: None };
        self.leave_to(route, cx);
    }

    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        let Some(theirs) = self.conflict.take() else { return };
        self.base = theirs.blob.clone();
        self.loaded = Some(theirs);
        self.says = None;
        self.error = None;
        self.save_draft(cx);
        cx.notify();
    }

    fn take_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(theirs) = self.conflict.take() else { return };
        self.base = theirs.blob.clone();
        let fresh = draft_of(&theirs);
        self.loaded = Some(theirs);
        self.says = None;
        self.error = None;
        self.drop_draft(cx);
        self.fill(fresh, window, cx);
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_some() || self.conflict.is_some() || (!self.is_new() && self.loaded.is_none()) {
            return;
        }
        let draft = self.draft(cx);
        let old_path = self.loaded.as_ref().map(|loaded| loaded.path.as_str());
        let Some(path) = path_for(&draft.title, old_path) else {
            self.error = Some("This title can't be used.".into());
            cx.notify();
            return;
        };
        if draft.text.trim().is_empty() {
            self.error = Some("GitHub doesn't take empty pages.".into());
            cx.notify();
            return;
        }
        if let Some(index) = &self.index
            && !is_path_free(&index.pages, &path, old_path)
        {
            self.error = Some("There is a page with this title already.".into());
            cx.notify();
            return;
        }
        if let Some(loaded) = &self.loaded
            && path == loaded.path
            && draft.text == loaded.text
            && draft.pictures.is_empty()
        {
            self.drop_draft(cx);
            self.leave_to(Route::Wiki { repo: self.repo.clone(), page: slug(&path).into(), rev: None }, cx);
            return;
        }
        let was = self.loaded.as_ref().map(|loaded| Old { path: loaded.path.clone(), base: self.base.clone() });
        let message = save_message(&draft.message, &title(&path), was.is_none());
        let change = WikiChange::Save { path: path.clone(), was, text: draft.text, message, pictures: draft.pictures };
        // Until GitHub has it, the draft is the only other copy.
        self.save_draft(cx);
        match hub(cx).read(cx).engine.create(self.account, Action::Wiki { repo: self.repo.clone(), change }) {
            Ok(id) => {
                self.asked = Some(Pending::Save { id, slug: slug(&path).into() });
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked.is_some() || self.conflict.is_some() {
            return;
        }
        let Some(loaded) = &self.loaded else { return };
        let page_title = title(&loaded.path);
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this page?")
                .description(format!("“{page_title}” will be removed from the wiki."))
                .show_cancel(true)
                .ok_text("Delete page")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.delete(cx));
                    true
                })
        });
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_some() || self.conflict.is_some() {
            return;
        }
        let Some(loaded) = &self.loaded else { return };
        let change = WikiChange::Delete {
            page: Old { path: loaded.path.clone(), base: self.base.clone() },
            message: delete_message(&title(&loaded.path)),
        };
        match hub(cx).read(cx).engine.create(self.account, Action::Wiki { repo: self.repo.clone(), change }) {
            Ok(id) => {
                self.asked = Some(Pending::Delete { id });
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = &self.asked else { return };
        let id = pending.id();
        let hub = hub(cx).read(cx);
        let entries = hub.store.outbox(Some(self.account)).unwrap_or_default();
        match entries.into_iter().find(|entry| entry.id as u64 == id) {
            Some(entry) if entry.state == OutboxState::Failed => {
                let _ = hub.engine.take_back(&entry);
                let raw = entry.error.as_deref().unwrap_or("GitHub refused, without saying why");
                let conflicted = is_conflict(raw);
                self.error = Some(refused::why(raw));
                self.asked = None;
                if conflicted && let Some(path) = &self.path {
                    let want = wants::page(&self.repo, path, None);
                    // It may be here already, and then nothing says that it changed.
                    let saved = hub.store.page_as::<Text>(self.account, &want.key()).ok().flatten();
                    self.conflict = saved.filter(|text| text.blob != self.base);
                    self.checking_conflict = self.conflict.is_none();
                    if self.conflict.is_some() {
                        self.error = None;
                    } else {
                        hub.engine.want(self.account, want, Priority::Now, 0);
                    }
                }
                cx.notify();
            }
            Some(_) => {}
            None => {
                let Some(pending) = self.asked.take() else { return };
                self.drop_draft(cx);
                let page = match pending {
                    Pending::Save { slug, .. } => slug,
                    Pending::Delete { .. } => String::new(),
                };
                self.leave_to(Route::Wiki { repo: self.repo.clone(), page, rev: None }, cx);
            }
        }
    }

    fn conflict_box(&self, theirs: &Text, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let keep = Button::new("keep-mine")
            .small()
            .label("Keep mine")
            .on_click(cx.listener(|this, _, _, cx| this.keep_mine(cx)));
        let take = Button::new("take-theirs")
            .small()
            .label("Take theirs")
            .on_click(cx.listener(|this, _, window, cx| this.take_theirs(window, cx)));
        vstack(10.)
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_attention_muted))
            .bg(color(p.bg_attention_muted))
            .child(
                hstack(8.)
                    .child(octicon(Octicon::Alert, p.fg_attention))
                    .child(div().flex_1().child("Somebody changed this page while you were writing.")),
            )
            .child(
                vstack(4.)
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(p.fg_muted))
                            .child("On GitHub now"),
                    )
                    .child(
                        div()
                            .id("conflict-theirs")
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .p(px(10.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .bg(color(p.bg_default))
                            .font_family(cx.look().code_font.clone())
                            .text_size(cx.look().code_size)
                            .text_color(color(p.fg_default))
                            .child(theirs.text.clone()),
                    ),
            )
            .child(hstack(8.).child(keep).child(take))
    }
}

impl Focusable for WikiEditPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if !self.is_new() && self.loaded.is_none() {
            self.focus.clone()
        } else if self.is_special_page() {
            self.body.focus_handle(cx)
        } else {
            self.title.focus_handle(cx)
        }
    }
}

impl Page for WikiEditPage {
    fn route(&self) -> Option<Route> {
        Some(Route::WikiEdit { repo: self.repo.clone(), page: self.page.clone() })
    }

    fn title(&self, _: &App) -> SharedString {
        Route::WikiEdit { repo: self.repo.clone(), page: self.page.clone() }.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        let name = if self.page.is_empty() {
            "New wiki page".to_string()
        } else {
            format!("Edit {}", self.page.replace('-', " "))
        };
        format!("{} · {name}", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Book, cx.palette().fg_muted)
    }
}

impl Render for WikiEditPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let page = div()
            .id("wiki-edit-page")
            .key_context("CreatePage")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit(cx)));

        if !self.is_new() {
            let Some(path) = &self.path else {
                let state = hub(cx).read(cx).engine.page_state(self.account, &self.index_key);
                let (account, repo) = (self.account, self.repo.clone());
                let retry = Rc::new(move |cx: &mut App| {
                    hub(cx).read(cx).engine.want(account, wants::index(&repo), Priority::Now, 0);
                });
                let empty = if self.index.is_some() { "This page isn't there." } else { "This wiki isn't there." };
                return page.child(state_box(self.account, &state, empty, retry, cx));
            };
            if format(path) == Some(Format::Other) {
                let url = Route::WikiEdit { repo: self.repo.clone(), page: self.page.clone() }.url();
                let words = div()
                    .text_color(color(p.fg_muted))
                    .child("This page isn't written in Markdown, so Oxel can't edit it here.");
                let way_out = crate::outside("write-in-browser", "Write on github.com", crate::Gap::Wiki, url);
                return page.child(vstack(12.).items_center().py(px(80.)).child(words).child(way_out));
            }
            if self.loaded.is_none() {
                let key = self.page_key().unwrap_or_default();
                let state = hub(cx).read(cx).engine.page_state(self.account, &key);
                let (account, repo, path) = (self.account, self.repo.clone(), path.clone());
                let retry = Rc::new(move |cx: &mut App| {
                    hub(cx).read(cx).engine.want(account, wants::page(&repo, &path, None), Priority::Now, 0);
                });
                return page.child(state_box(self.account, &state, "This page isn't there.", retry, cx));
            }
        }

        let busy = self.asked.is_some();
        let saving = matches!(self.asked, Some(Pending::Save { .. }));
        let deleting = matches!(self.asked, Some(Pending::Delete { .. }));
        let blocked = busy || self.conflict.is_some();
        let special = self.is_special_page();

        let says = self.says.map(|text| {
            let discard = Button::new("discard-draft").small().label("Discard the draft").on_click(cx.listener(
                |this, _, window, cx| {
                    this.drop_draft(cx);
                    this.says = None;
                    this.conflict = None;
                    this.error = None;
                    if let Some(loaded) = this.loaded.clone() {
                        this.base = loaded.blob.clone();
                        this.fill(draft_of(&loaded), window, cx);
                    } else {
                        this.fill(Draft::default(), window, cx);
                    }
                    cx.notify();
                },
            ));
            hstack(12.)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(color(p.bg_accent_muted))
                .child(div().flex_1().child(text))
                .child(discard)
        });

        let title_field = vstack(6.)
            .child(field_label("Title", !special, cx))
            .child(Input::new(&self.title).disabled(special).aria_label("Page title"))
            .children(special.then(|| small_note("Special pages like _Sidebar and _Footer keep their name.", cx)));

        let conflict = self.conflict.as_ref().map(|theirs| self.conflict_box(theirs, cx));

        let message_field = vstack(6.)
            .child(field_label("Edit message", false, cx))
            .child(Input::new(&self.message).aria_label("Edit message"));

        let save = Button::new("save-wiki-page")
            .primary()
            .label("Save page")
            .loading(saving)
            .disabled(blocked)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));

        let cancel = Button::new("cancel-wiki-page")
            .label("Cancel")
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)));

        let delete = (!self.is_new()).then(|| {
            Button::new("delete-wiki-page")
                .danger()
                .label("Delete page")
                .loading(deleting)
                .disabled(blocked)
                .on_click(cx.listener(|this, _, window, cx| this.confirm_delete(window, cx)))
        });

        let buttons = hstack(12.)
            .child(save)
            .child(cancel)
            .when(delete.is_some(), |row| row.child(div().flex_1()))
            .children(delete);

        let inner =
            vstack(16.)
                .child(
                    hstack(10.)
                        .child(octicon(Octicon::Book, p.fg_muted).size(px(20.)))
                        .child(heading(if self.is_new() { "New page" } else { "Edit page" })),
                )
                .children(says)
                .child(title_field)
                .children(conflict)
                .child(self.body.clone())
                .child(message_field)
                .children(self.error.clone().map(|text| trouble(text, cx)))
                .child(buttons);

        page.child(
            div()
                .id("wiki-edit-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(self.body.read(cx).scroll())
                .child(page_column(window).pt(px(24.)).pb(px(64.)).child(inner)),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn page(path: &str, text: &str, blob: &str) -> Text {
        Text { path: path.into(), text: text.into(), blob: blob.into(), ..Default::default() }
    }

    #[test]
    fn path_for_new_unchanged_and_renamed() {
        assert_eq!(path_for("Getting started", None), Some("Getting-started.md".into()));
        assert_eq!(path_for("  ", None), None);
        assert_eq!(path_for(".hidden", None), None);

        assert_eq!(
            path_for("Deploying it", Some("guides/Deploying-it.markdown")),
            Some("guides/Deploying-it.markdown".into())
        );
        assert_eq!(
            path_for("New guide", Some("guides/Deploying-it.markdown")),
            Some("guides/New-guide.markdown".into())
        );
        assert_eq!(path_for("Other", Some("Home.MD")), Some("Other.MD".into()));
        assert_eq!(path_for("_Sidebar", Some("_Sidebar.md")), Some("_Sidebar.md".into()));
        assert_eq!(path_for(".bad", Some("guides/Home.md")), None);
    }

    #[test]
    fn path_free_ignores_self() {
        let pages: Vec<String> = ["Home.md", "guides/Setup.md"].into_iter().map(String::from).collect();
        assert!(!is_path_free(&pages, "Home.md", None));
        assert!(!is_path_free(&pages, "home.md", None));
        assert!(is_path_free(&pages, "About.md", None));

        assert!(is_path_free(&pages, "Home.md", Some("Home.md")));
        assert!(is_path_free(&pages, "home.md", Some("Home.md")));
        assert!(!is_path_free(&pages, "Setup.md", Some("Home.md")));
    }

    #[test]
    fn default_messages() {
        assert_eq!(save_message("", "Home", true), "Created Home (markdown)");
        assert_eq!(save_message("   ", "Getting started", false), "Updated Getting started (markdown)");
        assert_eq!(save_message(" Fix typo ", "Home", false), "Fix typo");
        assert_eq!(delete_message("Home"), "Destroyed Home (markdown)");
    }

    #[test]
    fn draft_differs_from_github() {
        let on = page("guides/Home.md", "hello", "abc");
        let same = draft_of(&on);
        assert!(!draft_differs(&same, Some(&on)));

        let mut edited = same.clone();
        edited.text = "changed".into();
        assert!(draft_differs(&edited, Some(&on)));

        let mut with_msg = same.clone();
        with_msg.message = "note".into();
        assert!(draft_differs(&with_msg, Some(&on)));

        let mut with_pic = same.clone();
        with_pic.pictures.push(Picture { path: "images/a.png".into(), blob: "1".into() });
        assert!(draft_differs(&with_pic, Some(&on)));

        assert!(!draft_differs(&Draft::default(), None));
        assert!(draft_differs(&Draft { title: "Hi".into(), ..Default::default() }, None));
    }
}
