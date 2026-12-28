//! The form for a new gist, and for changing one: several files, with a description.

use std::{collections::HashSet, path::PathBuf, time::Duration};

use github::gists::Gist;
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use store::{Change, OutboxState};
use sync::{
    Action, Created, Priority,
    gists::{self as wants, FileChange, GistChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Editor, EditorState, Input, InputEvent, InputState,
    Octicon, WindowExt, color, octicon,
};

use super::{Leave, Send, secret_tag};
use crate::{
    Page, Route,
    bits::{heading, hstack, icon_button, page_column, vstack},
    code::state_box,
    hub,
    hub::How,
    refused,
    repos::{field_label, small_note, trouble},
};

/// GitHub cuts larger files, and an editor for them would be slow.
const MAX_FILE: u64 = 1 << 20;

/// What is in the form, kept until GitHub has it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Draft {
    description: String,
    public: bool,
    files: Vec<DraftFile>,
    /// The revision this changes. Empty for a new gist.
    on: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct DraftFile {
    /// What GitHub calls it. `None` for a new one.
    old: Option<String>,
    name: String,
    /// `None` for a file that can't be edited here.
    text: Option<String>,
}

struct Field {
    id: usize,
    old: Option<String>,
    name: Entity<InputState>,
    editor: Option<Entity<EditorState>>,
}

pub struct GistForm {
    account: u64,
    /// Whose gist and its id, if it exists already.
    of: Option<(String, String)>,
    /// How that is on GitHub.
    gist: Option<Gist>,
    about: Entity<InputState>,
    public: bool,
    fields: Vec<Field>,
    fields_made: usize,
    /// The change GitHub hasn't answered yet.
    asked: Option<u64>,
    error: Option<String>,
    says: Option<&'static str>,
    save: Option<Task<()>>,
    focus: FocusHandle,
}

fn draft_key(account: u64, id: &str) -> String {
    format!("gist-draft:{account}:{id}")
}

/// Opens the form for a new gist with this text in it, besides what waits there already.
pub fn new_gist_with(account: u64, name: &str, text: String, cx: &mut App) {
    let store = hub(cx).read(cx).store.clone();
    let key = draft_key(account, "");
    let mut draft = store.setting::<Option<Draft>>(&key).ok().flatten().flatten().unwrap_or_default();
    draft.files.retain(|file| file.text.as_ref().is_some_and(|text| !text.trim().is_empty()));
    let name = name.rsplit('/').next().unwrap_or(name);
    draft.files.push(DraftFile { old: None, name: free_name(name, &draft.files), text: Some(text) });
    let _ = store.set_setting(&key, &Some(draft));
    hub(cx).clone().update(cx, |hub, cx| hub.open(account, Route::NewGist, false, cx));
}

/// `name`, or `name-2` if there is one already.
fn free_name(name: &str, files: &[DraftFile]) -> String {
    let taken = |name: &str| files.iter().any(|file| file.name == name);
    let (stem, end) = match name.rfind('.').filter(|at| *at > 0) {
        Some(at) => name.split_at(at),
        None => (name, ""),
    };
    let names = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{stem}-{n}{end}")));
    names.into_iter().find(|name| name.is_empty() || !taken(name)).unwrap_or_default()
}

/// Files without a name get GitHub's: `gistfile1.txt`.
fn with_names(files: &mut [DraftFile]) {
    for i in 0..files.len() {
        if files[i].name.trim().is_empty() {
            let free = (i + 1..).map(|n| format!("gistfile{n}.txt")).find(|name| files.iter().all(|f| f.name != *name));
            files[i].name = free.unwrap_or_default();
        } else {
            files[i].name = files[i].name.trim().to_string();
        }
    }
}

/// Why GitHub would refuse these files.
fn problem(files: &[DraftFile]) -> Option<String> {
    let mut seen = HashSet::new();
    for file in files {
        if file.name.contains('/') {
            return Some(format!("“{}” has a slash in it. Gists have no folders.", file.name));
        }
        if !seen.insert(&file.name) {
            return Some(format!("Two files are called “{}”.", file.name));
        }
        if file.text.as_ref().is_some_and(|text| text.trim().is_empty()) {
            return Some(format!("“{}” is empty. GitHub doesn't take empty files.", file.name));
        }
    }
    files.is_empty().then(|| "A gist needs at least one file.".into())
}

/// How these files differ from the ones on GitHub.
fn file_changes(gist: &Gist, files: &[DraftFile]) -> Vec<FileChange> {
    let mut changes = vec![];
    for (name, _) in gist.files.iter().filter(|(name, _)| !files.iter().any(|f| f.old.as_ref() == Some(name))) {
        // Another one may have taken its name.
        if !files.iter().any(|f| f.name == *name) {
            changes.push(FileChange { name: name.clone(), new_name: None, content: None, delete: true });
        }
    }
    for file in files {
        // One name is there once, so a new file under an old name changes the old one.
        let known = file.old.clone().or_else(|| gist.files.contains_key(&file.name).then(|| file.name.clone()));
        let was = known.as_ref().and_then(|name| gist.files.get(name));
        let content = file.text.clone().filter(|text| was.is_none_or(|was| was.content.as_ref() != Some(text)));
        let name = known.unwrap_or_else(|| file.name.clone());
        let new_name = (name != file.name).then(|| file.name.clone());
        if content.is_some() || new_name.is_some() {
            changes.push(FileChange { name, new_name, content, delete: false });
        }
    }
    changes
}

/// A gist as the form shows it at first.
fn draft_of(gist: &Gist) -> Draft {
    let file = |(name, file): (&String, &github::gists::GistFile)| DraftFile {
        old: Some(name.clone()),
        name: name.clone(),
        text: file.content.clone().filter(|_| !file.is_binary() && !file.truncated),
    };
    Draft {
        description: gist.description.clone(),
        public: gist.public,
        files: gist.files.iter().map(file).collect(),
        on: gist.history.first().map(|r| r.version.clone()).unwrap_or_default(),
    }
}

impl GistForm {
    /// `of` is whose gist to change, and its id. `None` is for a new one.
    pub fn new(account: u64, of: Option<(String, String)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            if this.save.is_some() {
                this.save_draft(cx);
            }
        })
        .detach();
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account && Some(key) == this.key().as_ref() => {
                this.answered(window, cx);
            }
            Change::Outbox(account) if *account == this.account => this.look(cx),
            _ => {}
        })
        .detach();
        let about = cx.new(|cx| InputState::new(window, cx).placeholder("What it is for"));
        cx.subscribe(&about, |this, _, event: &InputEvent, cx| this.on_input(event, cx)).detach();
        let mut this = Self {
            account,
            of,
            gist: None,
            about,
            public: false,
            fields: vec![],
            fields_made: 0,
            asked: None,
            error: None,
            says: None,
            save: None,
            focus: cx.focus_handle(),
        };
        match &this.of {
            Some((_, id)) => {
                // Not what is saved: changes go on top of what GitHub has.
                hub(cx).read(cx).engine.want(account, wants::gist(id, None), Priority::Now, 0);
            }
            None => {
                let mut draft = this.saved_draft(cx).unwrap_or_default();
                if draft.files.is_empty() {
                    draft.files.push(DraftFile { text: Some(String::new()), ..Default::default() });
                }
                this.fill(draft, window, cx);
            }
        }
        this
    }

    fn id(&self) -> &str {
        self.of.as_ref().map_or("", |(_, id)| id)
    }

    fn key(&self) -> Option<String> {
        self.of.as_ref().map(|(_, id)| wants::gist(id, None).key())
    }

    fn saved_draft(&self, cx: &App) -> Option<Draft> {
        hub(cx).read(cx).store.setting::<Option<Draft>>(&draft_key(self.account, self.id())).ok().flatten().flatten()
    }

    /// GitHub said how the gist is now.
    fn answered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key().filter(|_| self.gist.is_none()) else { return };
        let hub = hub(cx).read(cx);
        let state = hub.engine.page_state(self.account, &key);
        if state.loading || state.error.is_some() {
            cx.notify();
            return;
        }
        let Some(gist) = hub.store.page_as::<Gist>(self.account, &key).ok().flatten() else { return };
        let now = draft_of(&gist);
        let draft = self.saved_draft(cx);
        self.says = draft.as_ref().map(|draft| {
            if draft.on == now.on {
                "This is your draft from the last time."
            } else {
                "This is your draft from the last time. The gist changed since, and saving replaces that."
            }
        });
        self.gist = Some(gist);
        self.fill(draft.unwrap_or(now), window, cx);
        cx.notify();
    }

    fn fill(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.about.update(cx, |field, cx| field.set_value(draft.description, window, cx));
        self.public = draft.public;
        self.fields.clear();
        for file in draft.files {
            self.add_field(file, window, cx);
        }
        // Filling the fields in counts as typing.
        self.save = None;
    }

    fn add_field(&mut self, file: DraftFile, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Name with its ending, such as notes.md").default_value(file.name)
        });
        cx.subscribe(&name, |this, _, event: &InputEvent, cx| this.on_input(event, cx)).detach();
        let editor = file.text.map(|text| {
            let editor = cx.new(|cx| EditorState::new(window, cx).soft_wrap(true));
            editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| this.on_input(event, cx)).detach();
            editor
        });
        self.fields_made += 1;
        self.fields.push(Field { id: self.fields_made, old: file.old, name, editor });
        self.color(cx);
    }

    fn on_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.color(cx);
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = this.update(cx, |this, cx| this.save_draft(cx));
        }));
        cx.notify();
    }

    /// Colors each text by what its file is called now.
    fn color(&self, cx: &mut Context<Self>) {
        for field in &self.fields {
            let language = ui::language(&field.name.read(cx).value()).unwrap_or("text");
            if let Some(editor) = field.editor.as_ref().filter(|e| e.read(cx).language_name() != language) {
                editor.update(cx, |editor, cx| editor.set_highlighter(language, cx));
            }
        }
    }

    fn draft(&self, cx: &App) -> Draft {
        let file = |field: &Field| DraftFile {
            old: field.old.clone(),
            name: field.name.read(cx).value().to_string(),
            text: field.editor.as_ref().map(|editor| editor.read(cx).value().to_string()),
        };
        Draft {
            description: self.about.read(cx).value().to_string(),
            public: self.public,
            files: self.fields.iter().map(file).collect(),
            on: self.gist.as_ref().map(|gist| draft_of(gist).on).unwrap_or_default(),
        }
    }

    /// Whether there is anything that would be lost.
    fn is_changed(&self, draft: &Draft) -> bool {
        match &self.gist {
            Some(gist) => *draft != draft_of(gist),
            None => !draft.description.is_empty() || draft.files.iter().any(|f| f.text.as_deref() != Some("")),
        }
    }

    fn save_draft(&self, cx: &App) {
        if self.of.is_some() && self.gist.is_none() {
            return;
        }
        let draft = Some(self.draft(cx)).filter(|draft| self.is_changed(draft));
        let _ = hub(cx).read(cx).store.set_setting(&draft_key(self.account, self.id()), &draft);
    }

    fn drop_draft(&mut self, cx: &App) {
        self.save = None;
        let _ = hub(cx).read(cx).store.set_setting(&draft_key(self.account, self.id()), &None::<Draft>);
    }

    fn add_dropped(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async move {
            let read = |path: &PathBuf| {
                let size = path.metadata().ok().filter(|m| m.is_file())?.len();
                let text = (size <= MAX_FILE).then(|| std::fs::read(path).ok())??;
                let text = String::from_utf8(text).ok().filter(|text| !text.contains('\0'))?;
                Some((path.file_name()?.to_string_lossy().into_owned(), text))
            };
            let files: Vec<_> = paths.iter().filter_map(read).collect();
            let left_out = paths.len() - files.len();
            (files, left_out)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (files, left_out) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // The empty field that a new gist starts with.
                this.fields.retain(|field| {
                    field.old.is_some()
                        || field.editor.as_ref().is_none_or(|e| !e.read(cx).value().is_empty())
                        || !field.name.read(cx).value().is_empty()
                        || files.is_empty()
                });
                for (name, text) in files {
                    let name = free_name(&name, &this.draft(cx).files);
                    this.add_field(DraftFile { old: None, name, text: Some(text) }, window, cx);
                }
                this.changed(cx);
                if left_out > 0 {
                    this.error = Some("Only text files of up to 1 MB fit here. The others were left out.".into());
                }
            });
        })
        .detach();
    }

    fn remove(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.fields.len() > 1 {
            self.fields.retain(|field| field.id != id);
            self.changed(cx);
            return;
        }
        // GitHub deletes a gist without files, so ask for just that.
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this gist?")
                .description("This is its last file. Without it, the gist goes too, with its revisions and comments.")
                .show_cancel(true)
                .ok_text("Delete gist")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let action = Action::Gist { change: GistChange::Delete { id: this.id().into() } };
                        if hub(cx).read(cx).engine.act(this.account, action).is_ok() {
                            this.drop_draft(cx);
                            let mine = Route::Gists { login: String::new(), tab: Default::default() };
                            this.leave_to(mine, cx);
                        }
                    });
                    true
                })
        });
    }

    fn leave_to(&self, route: Route, cx: &mut App) {
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_some() || (self.of.is_some() && self.gist.is_none()) {
            return;
        }
        let mut draft = self.draft(cx);
        with_names(&mut draft.files);
        self.error = problem(&draft.files);
        if self.error.is_some() {
            cx.notify();
            return;
        }
        let description = draft.description.trim().to_string();
        let change = match &self.gist {
            None => GistChange::Create {
                description,
                public: draft.public,
                files: draft.files.into_iter().map(|file| (file.name, file.text.unwrap_or_default())).collect(),
            },
            Some(gist) => {
                let files = file_changes(gist, &draft.files);
                if files.is_empty() && description == gist.description {
                    self.done(None, cx);
                    return;
                }
                GistChange::Edit { id: gist.id.clone(), description, files }
            }
        };
        // Until GitHub has it, the draft is the only other copy.
        self.save_draft(cx);
        match hub(cx).read(cx).engine.create(self.account, Action::Gist { change }) {
            Ok(entry) => self.asked = Some(entry),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.asked else { return };
        let hub = hub(cx).read(cx);
        let entries = hub.store.outbox(Some(self.account)).unwrap_or_default();
        match entries.into_iter().find(|entry| entry.id as u64 == id) {
            Some(entry) if entry.state == OutboxState::Failed => {
                let _ = hub.engine.take_back(&entry);
                self.error = Some(refused::why(entry.error.as_deref().unwrap_or("GitHub refused, without saying why")));
                self.asked = None;
                cx.notify();
            }
            Some(_) => {}
            None => {
                let created = hub.store.setting::<Created>(&format!("created:{id}")).ok().flatten();
                self.asked = None;
                self.done(created, cx);
            }
        }
    }

    /// GitHub has it, so the page of the gist takes this one's place.
    fn done(&mut self, created: Option<Created>, cx: &mut Context<Self>) {
        self.drop_draft(cx);
        let made = created.and_then(|c| c.repo.split_once('/').map(|(owner, id)| (owner.to_string(), id.to_string())));
        let route = match made.or(self.of.clone()) {
            Some((owner, id)) => Route::Gist { owner, id, sha: None },
            None => Route::Gists { login: String::new(), tab: Default::default() },
        };
        self.leave_to(route, cx);
    }

    // Drawing

    fn field(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let field = &self.fields[index];
        let id = field.id;
        let can_go = self.fields.len() > 1 || self.of.is_some();
        let lines = field.editor.as_ref().map_or(0, |e| e.read(cx).value().lines().count());
        let line = f32::from(cx.look().code_size) * 1.667;
        let height = (lines as f32 * line + 32.).clamp(200., 520.);
        let body = match &field.editor {
            Some(editor) => div()
                .h(px(height))
                .child(
                    Editor::new(editor)
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .aria_label("Text of the file")
                        .font_family(cx.look().code_font.clone())
                        .font_features(cx.look().code_features())
                        .text_size(cx.look().code_size),
                )
                .into_any_element(),
            None => div()
                .p(px(16.))
                .text_color(color(p.fg_muted))
                .child("This file isn't text or is too large to change here. It stays as it is.")
                .into_any_element(),
        };
        vstack(0.)
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .overflow_hidden()
            .child(
                hstack(8.)
                    .p(px(8.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(div().w(px(360.)).child(Input::new(&field.name).aria_label("Name of the file")))
                    .child(div().flex_1())
                    .when(can_go, |d| {
                        d.child(
                            icon_button(("remove-file", id), Octicon::Trash, "Remove this file", p)
                                .on_click(cx.listener(move |this, _, window, cx| this.remove(id, window, cx))),
                        )
                    }),
            )
            .child(body)
    }

    fn who_sees_it(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        if let Some(gist) = &self.gist {
            let words = if gist.public { "This gist is public." } else { "Anyone with the link can read it." };
            return hstack(8.)
                .children(secret_tag(gist.public, p))
                .child(small_note(format!("{words} GitHub doesn't let that be changed later."), cx));
        }
        let public = Checkbox::new("public-gist").label("Public").checked(self.public);
        let words = if self.public {
            "Everyone can find it. This can't be changed later."
        } else {
            "Secret isn't private: anyone with the link can read it. This can't be changed later."
        };
        hstack(12.)
            .child(public.on_change(cx.listener(|this, on: &bool, _, cx| {
                this.public = *on;
                this.changed(cx);
            })))
            .child(small_note(words, cx))
    }
}

impl Focusable for GistForm {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.fields.is_empty() { self.focus.clone() } else { self.about.focus_handle(cx) }
    }
}

impl Page for GistForm {
    fn title(&self, _: &App) -> SharedString {
        if self.of.is_some() { "Edit gist".into() } else { "New gist".into() }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::CodeSquare, cx.palette().fg_muted)
    }
}

impl Render for GistForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let page = div()
            .id("gist-form")
            .key_context("GistForm")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Send, _, cx| this.submit(cx)))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)));
        if let Some(key) = self.key().filter(|_| self.gist.is_none()) {
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let (account, id) = (self.account, self.id().to_string());
            let retry = std::rc::Rc::new(move |cx: &mut App| {
                hub(cx).read(cx).engine.want(account, wants::gist(&id, None), Priority::Now, 0);
            });
            return page.child(state_box(self.account, &state, "This gist isn't there.", retry, cx));
        }
        let busy = self.asked.is_some();
        let label = match (&self.of, self.public) {
            (Some(_), _) => "Save changes",
            (None, true) => "Create public gist",
            (None, false) => "Create secret gist",
        };
        let fields: Vec<_> = (0..self.fields.len()).map(|i| self.field(i, cx).into_any_element()).collect();
        let says = self.says.map(|text| {
            let discard = Button::new("discard-draft").small().label("Discard the draft").on_click(cx.listener(
                |this, _, window, cx| {
                    this.drop_draft(cx);
                    this.says = None;
                    if let Some(gist) = &this.gist {
                        this.fill(draft_of(gist), window, cx);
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
        let add = Button::new("add-file").icon(Octicon::Plus).label("Add file").on_click(cx.listener(
            |this, _, window, cx| {
                this.add_field(DraftFile { text: Some(String::new()), ..Default::default() }, window, cx);
                this.changed(cx);
            },
        ));
        let send = Button::new("send-gist")
            .primary()
            .label(label)
            .loading(busy)
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        let inner = vstack(16.)
            .child(
                hstack(10.)
                    .child(octicon(Octicon::CodeSquare, p.fg_muted).size(px(20.)))
                    .child(heading(if self.of.is_some() { "Edit gist" } else { "New gist" })),
            )
            .children(says)
            .child(
                vstack(6.)
                    .child(field_label("Description", false, cx))
                    .child(Input::new(&self.about).aria_label("Description")),
            )
            .children(fields)
            .child(hstack(12.).child(add).child(small_note("Or drop text files anywhere on this page.", cx)))
            .child(self.who_sees_it(cx))
            .children(self.error.clone().map(|text| trouble(text, cx)))
            .child(hstack(12.).child(send));
        let hover = color(p.bg_accent_muted);
        page.child(
            div()
                .id("gist-form-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(hover))
                .on_drop(cx.listener(|this, dropped: &ExternalPaths, window, cx| {
                    this.add_dropped(dropped.paths().to_vec(), window, cx);
                }))
                .child(page_column(window).pt(px(24.)).pb(px(64.)).child(inner)),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::gists::GistFile;

    use super::*;

    fn file(old: Option<&str>, name: &str, text: &str) -> DraftFile {
        DraftFile { old: old.map(String::from), name: name.into(), text: Some(text.into()) }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let named =
            |name: &str, text: &str| (name.to_string(), GistFile { content: Some(text.into()), ..Default::default() });
        let gist = Gist {
            files: [named("a", "1"), named("b", "2"), named("c", "3"), named("d", "4")].into(),
            ..Default::default()
        };
        assert_eq!(file_changes(&gist, &draft_of(&gist).files), []);
        let files =
            [file(Some("a"), "a", "1"), file(Some("b"), "b.md", "2"), file(None, "c", "new"), file(None, "e", "5")];
        let seen: Vec<_> =
            file_changes(&gist, &files).into_iter().map(|c| (c.name, c.new_name, c.content, c.delete)).collect();
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            seen,
            [
                ("d".into(), None, None, true),
                ("b".into(), some("b.md"), None, false),
                ("c".into(), None, some("new"), false),
                ("e".into(), None, some("5"), false),
            ]
        );
    }

    #[test]
    fn files_get_names_and_are_checked() {
        let mut files = vec![file(None, "", "x"), file(None, " a.rs ", "y"), file(None, "", "z")];
        with_names(&mut files);
        assert_eq!(files.iter().map(|f| &*f.name).collect::<Vec<_>>(), ["gistfile1.txt", "a.rs", "gistfile3.txt"]);
        assert_eq!(problem(&files), None);
        assert_eq!(free_name("a.rs", &files), "a-2.rs");
        files.push(file(None, "a.rs", "again"));
        assert!(problem(&files).unwrap().starts_with("Two files"));
        assert!(problem(&[file(None, "a", " \n")]).unwrap().contains("is empty"));
        assert!(problem(&[file(None, "a/b", "x")]).unwrap().contains("slash"));
        assert!(problem(&[]).is_some());
    }
}
