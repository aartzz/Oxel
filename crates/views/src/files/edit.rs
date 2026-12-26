//! Writing a file, new or not, and saving it as a commit.

use std::{rc::Rc, time::Duration};

use github::workflow_check::{self, Problem};
use gpui_kit::{prelude::*, *};
use render::links::FilePlace;
use serde::{Deserialize, Serialize};
use store::Change;
use sync::{
    Priority,
    commit::{Content, FileChange},
    files::{self as wants, Editing, Found},
};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Editor, EditorCompletion, EditorState, Input, InputEvent,
    InputState, Octicon, PopupMenuItem, Position, Selectable, TabSize, WindowExt, color, octicon,
    set_editor_completions,
};

use super::{
    Changes, CommitChanges, Desk, Landed, buttons, note,
    text::{change, check_path, folder_of, indentation, name_of, with_returns, without_returns},
};
use crate::{
    How, Page, Route,
    bits::{hstack, page_column, strong, vstack},
    code::is_markdown,
    document::Document,
    hub,
    local::util::open_in_editor,
    page::CloseTab,
    patch::PatchList,
    repos::small_note,
};

/// How long after the last key a draft is saved.
const PAUSE: Duration = Duration::from_millis(500);
/// How long after the last key a workflow file is checked.
const CHECK_PAUSE: Duration = Duration::from_millis(400);

/// A version of the file on GitHub.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Version {
    /// `None` if it isn't there.
    text: Option<String>,
    /// The number git gives this text.
    id: String,
    /// The commit it was read from.
    commit: String,
    mode: Option<String>,
    /// Its lines end as on Windows.
    returns: bool,
}

impl Version {
    /// `None` if there is no text to edit. A new file, without a path, is on top of nothing.
    fn of(about: &Editing, path: &str) -> Option<Self> {
        let commit = about.head()?.to_string();
        if path.is_empty() {
            return Some(Self { commit, ..Self::default() });
        }
        let (text, returns) = match about.found() {
            Found::Text(text) => {
                let (text, returns) = without_returns(text);
                (Some(text), returns)
            }
            Found::Nothing => (None, false),
            _ => return None,
        };
        Some(Self { text, id: about.version().into(), commit, mode: about.mode(name_of(path)), returns })
    }

    fn text(&self) -> &str {
        self.text.as_deref().unwrap_or_default()
    }
}

/// What the user wrote and didn't commit yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Draft {
    path: String,
    text: String,
    /// What it was written on top of.
    on: Version,
    /// Filled in from a template rather than an earlier edit.
    #[serde(default)]
    seeded: bool,
}

fn new_file_draft_key(account: u64, repo: &str, branch: &str, folder: &str) -> String {
    format!("file-draft:{account}:{}:{branch}:{folder}/", repo.to_lowercase())
}

/// Opens the new-file page for `path` with `text` already filled in.
pub fn new_file_with(account: u64, repo: String, rev: String, path: String, text: String, cx: &mut App) {
    let folder = folder_of(&path).to_string();
    let branch = if rev.is_empty() { "HEAD" } else { &rev };
    let key = new_file_draft_key(account, &repo, branch, &folder);
    let store = hub(cx).read(cx).store.clone();
    // What somebody wrote and didn't commit is worth more than a template.
    let old = store.setting::<Option<Draft>>(&key).ok().flatten().flatten();
    if old.is_none_or(|old| old.seeded) {
        let draft = Draft { path, text, on: Version::default(), seeded: true };
        let _ = store.set_setting(&key, &Some(draft));
    }
    hub(cx).clone().update(cx, |hub, cx| {
        hub.open(account, Route::NewFile { repo, rev, folder }, false, cx);
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Edit,
    Preview,
    Changes,
}

/// Somebody else changed the file meanwhile.
struct Conflict {
    theirs: Version,
    /// What each side changed.
    diffs: [Entity<PatchList>; 2],
}

pub struct EditPage {
    desk: Desk,
    /// The path as it is typed.
    name: Entity<InputState>,
    editor: Entity<EditorState>,
    /// What the user writes on top of. `None` until GitHub answered.
    on: Option<Version>,
    tab: Tab,
    diff: Entity<PatchList>,
    /// The text that the diff and the preview are of.
    shown: Option<(String, String)>,
    preview: Entity<Document>,
    indent: TabSize,
    wrap: bool,
    conflict: Option<Conflict>,
    /// Asked again after GitHub said that the file changed.
    checking: bool,
    /// Something to say above the text, such as that a draft came back.
    says: Option<SharedString>,
    save: Option<Task<()>>,
    /// Problems found in a workflow file.
    problems: Vec<Problem>,
    workflow_check: Option<Task<()>>,
    workflow_completions: bool,
    focus: FocusHandle,
}

impl EditPage {
    /// `path` is empty for a new file in `folder`.
    pub fn new(
        account: u64,
        repo: String,
        rev: String,
        path: String,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let folder = if path.is_empty() { folder } else { folder_of(&path).into() };
        let typed = match path.is_empty() {
            true if folder.is_empty() => String::new(),
            true => format!("{folder}/"),
            false => path.clone(),
        };
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name your file…"));
        // This puts the cursor behind the folder, unlike a default value.
        name.update(cx, |name, cx| name.set_value(typed, window, cx));
        cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.typed(cx),
            InputEvent::PressEnter { .. } if this.tab == Tab::Edit => {
                this.editor.focus_handle(cx).focus(window, cx);
            }
            _ => {}
        })
        .detach();
        let wrap = is_markdown(&path);
        let editor = cx.new(|cx| EditorState::new(window, cx).soft_wrap(wrap));
        cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.typed(cx);
            }
        })
        .detach();
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, window, cx| match change {
            change if this.desk.is_about(change) => this.answered(window, cx),
            Change::Page(account, key) if *account == this.desk.account => {
                if this.tab == Tab::Preview && *key == this.preview_want(cx).key() {
                    this.fill_preview(cx);
                }
                // Maybe the names in the folder that the file goes to.
                cx.notify();
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        let mut this = Self {
            desk: Desk::new(account, repo, rev, path, folder),
            name,
            editor,
            on: None,
            tab: Tab::Edit,
            diff: cx.new(|_| PatchList::new(None)),
            shown: None,
            preview: cx.new(|_| Document::new(account)),
            indent: TabSize::default(),
            wrap,
            conflict: None,
            checking: false,
            says: None,
            save: None,
            problems: Vec::new(),
            workflow_check: None,
            workflow_completions: false,
            focus: cx.focus_handle(),
        };
        this.sync_workflow_completions(cx);
        this.desk.ask(0, cx);
        this.answered(window, cx);
        this
    }

    fn is_new(&self) -> bool {
        self.desk.path.is_empty()
    }

    fn draft_key(&self) -> String {
        let Desk { account, repo, branch, path, folder, .. } = &self.desk;
        // A new file in a folder isn't the same as the folder's name.
        let place = if path.is_empty() { format!("{folder}/") } else { path.clone() };
        format!("file-draft:{account}:{}:{branch}:{place}", repo.to_lowercase())
    }

    fn text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    fn path(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_string()
    }

    fn is_changed(&self, cx: &App) -> bool {
        let Some(on) = &self.on else { return false };
        let path = self.path(cx);
        let moved = if self.is_new() { !path.is_empty() && !path.ends_with('/') } else { path != self.desk.path };
        moved || *self.editor.read(cx).text() != *on.text()
    }

    fn answered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.desk.read(cx);
        cx.notify();
        let Some(about) = self.desk.about.clone() else { return };
        let Some(now) = Version::of(&about, &self.desk.path) else { return };
        match self.on.clone() {
            None => self.start(now, window, cx),
            Some(_) if !self.checking => {}
            Some(on) if on.id == now.id => {
                // The branch moved on, but not here.
                self.says = Some(
                    format!("{} moved on, but nobody changed this file. You can commit again.", self.desk.branch)
                        .into(),
                );
                (self.on, self.checking) = (Some(now), false);
            }
            Some(on) => self.disagree(&on, now, cx),
        }
    }

    /// Fills the editor for the first time: with the draft, if there is one.
    fn start(&mut self, now: Version, window: &mut Window, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let mut draft: Option<Draft> = store.setting(&self.draft_key()).ok().flatten().flatten();
        if self.is_new() && self.desk.branch != "HEAD" {
            let head_key = new_file_draft_key(self.desk.account, &self.desk.repo, "HEAD", &self.desk.folder);
            if let Some(found) = store.setting::<Option<Draft>>(&head_key).ok().flatten().flatten() {
                let _ = store.set_setting(&head_key, &None::<Draft>);
                draft = draft.or(Some(found));
            }
        }
        let draft = draft.filter(|d| d.text != now.text() || d.path != self.desk.path);
        if draft.is_none() && now.text.is_none() && !self.is_new() {
            // There is no such file.
            return;
        }
        let text = draft.as_ref().map_or_else(|| now.text().to_string(), |d| d.text.clone());
        let indent_path = draft.as_ref().map_or(self.desk.path.as_str(), |d| d.path.as_str());
        let (width, tabs) = indentation(indent_path, &text);
        self.indent = TabSize { tab_size: width, hard_tabs: tabs };
        let indent = self.indent;
        self.editor.update(cx, |editor, cx| {
            editor.set_tab_size(indent, cx);
            editor.set_value(text, window, cx);
        });
        if let Some(draft) = draft {
            self.name.update(cx, |name, cx| name.set_value(draft.path.clone(), window, cx));
            self.color(cx);
            if draft.on.id == now.id {
                if !draft.seeded {
                    self.says = Some("This is what you wrote last time and didn't commit.".into());
                }
            } else {
                self.on = Some(draft.on.clone());
                self.disagree(&draft.on, now, cx);
                return;
            }
        } else {
            self.color(cx);
        }
        self.sync_workflow_completions(cx);
        self.schedule_workflow_check(Duration::ZERO, cx);
        self.on = Some(now);
        if self.focus.is_focused(window) {
            self.focus_handle(cx).focus(window, cx);
        }
    }

    /// Both sides changed the file. The user decides.
    fn disagree(&mut self, on: &Version, theirs: Version, cx: &mut Context<Self>) {
        self.checking = false;
        let (path, mine) = (self.desk.path.clone(), self.text(cx));
        if theirs.text.as_deref() == Some(&*mine) {
            // The same change twice.
            self.on = Some(theirs);
            return;
        }
        let was = Some((&*path, on.text()));
        let files = [change(&path, was, theirs.text.as_deref()), change(&path, was, Some(&mine))];
        let diffs = files.map(|file| {
            cx.new(|cx| {
                let mut list = PatchList::new(None);
                list.set_files(vec![file], cx);
                list
            })
        });
        self.conflict = Some(Conflict { theirs, diffs });
    }

    fn use_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conflict) = self.conflict.take() else { return };
        self.on = Some(conflict.theirs);
        self.says = Some("Your version is in place of the other one now. Look at the changes, then commit.".into());
        self.show(Tab::Edit, window, cx);
        self.keep_draft(cx);
    }

    fn use_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conflict) = self.conflict.take() else { return };
        self.drop_draft(cx);
        if conflict.theirs.text.is_none() {
            self.cancel_now(cx);
            return;
        }
        let path = self.desk.path.clone();
        self.name.update(cx, |name, cx| name.set_value(path, window, cx));
        let text = conflict.theirs.text().to_string();
        self.editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
        self.on = Some(conflict.theirs);
        self.says = Some("This is the version on GitHub now. What you wrote is gone.".into());
        self.sync_workflow_completions(cx);
        self.schedule_workflow_check(Duration::ZERO, cx);
        self.show(Tab::Edit, window, cx);
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.says = None;
        self.keep_draft(cx);
        self.sync_workflow_completions(cx);
        self.schedule_workflow_check(CHECK_PAUSE, cx);
        cx.notify();
    }

    fn sync_workflow_completions(&mut self, cx: &mut Context<Self>) {
        let on = workflow_check::is_workflow_path(&self.path(cx));
        if on == self.workflow_completions {
            return;
        }
        self.workflow_completions = on;
        self.editor.update(cx, |editor, _| {
            if on {
                set_editor_completions(
                    editor,
                    Some(|text: &str, offset: usize| {
                        workflow_check::complete(text, offset)
                            .into_iter()
                            .map(|c| EditorCompletion {
                                label: c.insert.trim_end().to_string(),
                                insert: c.insert,
                                detail: c.detail,
                                replace: c.replace,
                            })
                            .collect()
                    }),
                );
            } else {
                set_editor_completions(editor, None::<fn(&str, usize) -> Vec<EditorCompletion>>);
            }
        });
    }

    fn schedule_workflow_check(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if !workflow_check::is_workflow_path(&self.path(cx)) {
            self.workflow_check = None;
            self.problems.clear();
            return;
        }
        let text = self.text(cx);
        self.workflow_check = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let found = cx.background_spawn(async move { workflow_check::check(&text) }).await;
            let _ = this.update(cx, |this, cx| {
                if workflow_check::is_workflow_path(&this.path(cx)) {
                    this.problems = found;
                } else {
                    this.problems.clear();
                }
                cx.notify();
            });
        }));
    }

    fn jump_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let row = line.saturating_sub(1) as u32;
        self.tab = Tab::Edit;
        self.editor.update(cx, |editor, cx| {
            editor.set_cursor_position(Position::new(row, 0), window, cx);
        });
        cx.notify();
    }

    fn problems_list(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.tab != Tab::Edit || self.problems.is_empty() {
            return None;
        }
        let p = cx.palette();
        let hover_bg = p.control_transparent_bg_hover;
        let rows = self.problems.iter().enumerate().map(|(i, problem)| {
            let line = problem.line;
            let message = problem.message.clone();
            div()
                .id(("workflow-problem", i))
                .role(Role::Button)
                .aria_label(format!("Go to line {line}: {message}"))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(6.))
                .text_size(px(12.))
                .cursor_pointer()
                .hover(move |s| s.bg(color(hover_bg)))
                .on_click(cx.listener(move |this, _, window, cx| this.jump_to_line(line, window, cx)))
                .child(octicon(Octicon::Alert, p.fg_attention))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(p.fg_default))
                        .child(format!("Line {line}:")),
                )
                .child(div().flex_1().min_w_0().text_color(color(p.fg_muted)).child(message))
        });
        Some(
            div()
                .id("workflow-problems")
                .flex_none()
                .max_h(px(140.))
                .overflow_y_scroll()
                .bg(color(p.bg_muted))
                .border_t_1()
                .border_color(color(p.border_default))
                .children(rows),
        )
    }

    fn keep_draft(&mut self, cx: &mut Context<Self>) {
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                this.look_at_folder(60, cx);
                this.color(cx);
                this.save_draft(cx);
                cx.notify();
            });
        }));
    }

    /// Colors the text by what the file is called now.
    fn color(&self, cx: &mut Context<Self>) {
        let language = ui::language(&self.path(cx)).unwrap_or("text");
        if self.editor.read(cx).language_name() != language {
            self.editor.update(cx, |editor, cx| editor.set_highlighter(language, cx));
        }
    }

    fn save_draft(&self, cx: &App) {
        let Some(on) = self.on.clone() else { return };
        let draft = Draft { path: self.path(cx), text: self.text(cx), on, seeded: false };
        let draft = self.is_changed(cx).then_some(draft);
        let _ = hub(cx).read(cx).store.set_setting(&self.draft_key(), &draft);
    }

    fn drop_draft(&mut self, cx: &App) {
        self.save = None;
        let _ = hub(cx).read(cx).store.set_setting(&self.draft_key(), &None::<Draft>);
    }

    /// The names in the folder that the file goes to, if it isn't the one it came from.
    fn other_folder(&self, cx: &App) -> Option<sync::Want> {
        let path = self.path(cx);
        let folder = folder_of(&path);
        (folder != self.desk.folder).then(|| wants::editing_in(&self.desk.repo, &self.desk.branch, "", folder))
    }

    fn look_at_folder(&self, max_age: u64, cx: &App) {
        if let Some(want) = self.other_folder(cx) {
            hub(cx).read(cx).engine.want(self.desk.account, want, Priority::Now, max_age);
        }
    }

    /// The path, if a file can go there. An empty reason means that there is nothing to say yet.
    fn checked_path(&self, cx: &App) -> Result<String, &'static str> {
        let typed = self.path(cx);
        if self.is_new() && (typed.is_empty() || typed.ends_with('/')) {
            return Err("");
        }
        let path = check_path(&typed)?;
        if path == self.desk.path {
            return Ok(path);
        }
        let taken = match self.other_folder(cx) {
            None => self.desk.about.as_ref().is_some_and(|about| about.is_taken(name_of(&path))),
            Some(want) => match hub(cx).read(cx).saved::<Editing>(self.desk.account, &want) {
                Some(about) => about.is_taken(name_of(&path)),
                None => return Err(""),
            },
        };
        if taken { Err("There is something with this name already.") } else { Ok(path) }
    }

    fn is_ready(&self, cx: &App) -> bool {
        self.conflict.is_none() && !self.checking && self.is_changed(cx) && self.checked_path(cx).is_ok()
    }

    fn preview_want(&self, cx: &App) -> sync::Want {
        wants::preview(&self.desk.repo, &self.text(cx))
    }

    fn fill_preview(&mut self, cx: &mut Context<Self>) {
        let want = self.preview_want(cx);
        let hub = hub(cx).read(cx);
        if let Ok(Some(saved)) = hub.store.page(self.desk.account, &want.key()) {
            let place = FilePlace::new(&self.desk.repo, &self.desk.branch, &self.path(cx));
            self.preview.update(cx, |preview, cx| preview.set_html(&saved.body, place, cx));
        }
        cx.notify();
    }

    fn show(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        match tab {
            Tab::Edit => {}
            Tab::Preview => {
                let want = self.preview_want(cx);
                hub(cx).read(cx).engine.want(self.desk.account, want, Priority::Now, 24 * 60 * 60);
                self.fill_preview(cx);
            }
            Tab::Changes => self.compare(cx),
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        let now = (self.path(cx), self.text(cx));
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        let was = self.on.clone().and_then(|on| Some((self.desk.path.clone(), on.text?)));
        let (path, text) = now.clone();
        let work = cx.background_spawn(async move {
            let was = was.as_ref().map(|(path, text)| (&**path, &**text));
            change(if path.is_empty() { "New file" } else { &path }, was, Some(&text))
        });
        cx.spawn(async move |this, cx| {
            let file = work.await;
            let _ = this.update(cx, |this, cx| {
                this.shown = Some(now);
                let files = if file.patch.is_none() && file.status == "modified" { vec![] } else { vec![file] };
                this.diff.update(cx, |diff, cx| diff.set_files(files, cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_now(&mut self, cx: &mut Context<Self>) {
        let (account, back) = (self.desk.account, self.back());
        hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, back, cx));
    }

    fn set_indent(&mut self, indent: TabSize, cx: &mut Context<Self>) {
        self.indent = indent;
        self.editor.update(cx, |editor, cx| editor.set_tab_size(indent, cx));
        cx.notify();
    }

    /// Why this file can't be edited here, if it can't.
    fn cannot(&self) -> Option<&'static str> {
        let about = self.desk.about.as_ref().filter(|_| !self.is_new())?;
        Some(match about.found() {
            Found::Text(_) => return None,
            Found::Nothing if self.on.is_some() => return None,
            Found::Nothing => "There is no such file on this branch.",
            Found::Folder => "This is a folder. Open one of its files to edit it.",
            Found::Binary => "This file isn't text, so it can't be edited here.",
            Found::OtherEncoding => {
                "This file isn't in UTF-8. Saving it here would change letters that you didn't touch."
            }
            Found::TooLarge => "This file is larger than 1 MB. Edit it in a clone.",
            Found::Lfs => "Git LFS keeps this file somewhere else. Edit it in a clone.",
        })
    }

    fn head(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let why = self.checked_path(cx).err().filter(|why| !why.is_empty());
        let field = Input::new(&self.name).prefix(octicon(Octicon::File, p.fg_muted)).aria_label("Path of the file");
        let name = self.desk.repo.split('/').next_back().unwrap_or_default().to_string();
        let narrow = window.viewport_size().width < px(900.);
        let field = hstack(8.)
            .flex_1()
            .min_w_0()
            .when(!narrow, |d| {
                d.child(strong(name).flex_none().text_size(px(16.)))
                    .child(div().text_color(color(p.fg_muted)).child("/"))
            })
            .child(div().flex_1().min_w(px(160.)).max_w(px(560.)).child(field))
            .child(self.desk.on_branch(cx));
        vstack(4.)
            .child(hstack(16.).child(field).child(buttons(self.is_ready(cx), cx)))
            .children(why.map(|why| small_note(why, cx).text_color(color(p.fg_danger))))
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let one = |id: &'static str, label: &'static str, tab: Tab| {
            let on = self.tab == tab;
            let button = Button::new(id).small().label(label).selected(on).when(!on, ButtonVariants::ghost);
            button.on_click(cx.listener(move |this, _, window, cx| this.show(tab, window, cx)))
        };
        let markdown = is_markdown(&self.path(cx));
        let TabSize { tab_size, hard_tabs } = self.indent;
        let view = cx.weak_entity();
        let indent = Button::new("indent").small().ghost().dropdown_caret(true);
        let indent = indent.label(format!("{}: {tab_size}", if hard_tabs { "Tabs" } else { "Spaces" }));
        let indent = indent.accessibility_label("Indentation").dropdown_menu(move |mut menu, _, _| {
            let item = |label: String, on: bool, to: TabSize| {
                let view = view.clone();
                PopupMenuItem::new(label).checked(on).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_indent(to, cx));
                })
            };
            menu = menu.label("Indent with");
            for (label, tabs) in [("Spaces", false), ("Tabs", true)] {
                menu = menu.item(item(label.into(), hard_tabs == tabs, TabSize { tab_size, hard_tabs: tabs }));
            }
            menu = menu.separator().label("Width");
            for width in [2, 3, 4, 8] {
                menu = menu.item(item(width.to_string(), tab_size == width, TabSize { tab_size: width, hard_tabs }));
            }
            menu
        });
        let wrap = Button::new("wrap").small().ghost().label(if self.wrap { "Wrap: on" } else { "Wrap: off" });
        let wrap = wrap.on_click(cx.listener(|this, _, window, cx| {
            this.wrap = !this.wrap;
            let wrap = this.wrap;
            this.editor.update(cx, |editor, cx| editor.set_soft_wrap(wrap, window, cx));
            cx.notify();
        }));
        hstack(4.)
            .flex_none()
            .h(px(44.))
            .px(px(8.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(one("tab-edit", "Edit", Tab::Edit))
            .when(markdown, |d| d.child(one("tab-preview", "Preview", Tab::Preview)))
            .child(one("tab-changes", "Changes", Tab::Changes))
            .child(div().flex_1())
            .when(self.tab == Tab::Edit, |d| d.child(indent).child(wrap))
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let quiet = |text: &'static str| {
            let text = div().text_color(color(cx.palette().fg_muted)).child(text);
            div().size_full().flex().items_center().justify_center().child(text).into_any_element()
        };
        match self.tab {
            Tab::Edit => Editor::new(&self.editor)
                .appearance(false)
                .bordered(false)
                .h(relative(1.))
                .aria_label("Text of the file")
                .font_family(cx.look().code_font.clone())
                .font_features(cx.look().code_features())
                .text_size(cx.look().code_size)
                .into_any_element(),
            Tab::Preview if self.text(cx).trim().is_empty() => quiet("Nothing to preview."),
            Tab::Preview => {
                let state = hub(cx).read(cx).engine.page_state(self.desk.account, &self.preview_want(cx).key());
                match state.error {
                    Some(_) => quiet("GitHub can't draw it now. Your text is safe."),
                    None if self.preview.read(cx).is_empty() => quiet("Drawing…"),
                    None => self.preview.clone().into_any_element(),
                }
            }
            Tab::Changes if !self.is_changed(cx) => quiet("Nothing changed yet."),
            Tab::Changes => div().size_full().px(px(8.)).child(self.diff.clone()).into_any_element(),
        }
    }

    fn conflict_view(&self, conflict: &Conflict, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let gone = conflict.theirs.text.is_none();
        let name = name_of(&self.desk.path).to_string();
        let what = if gone { "deleted" } else { "changed" };
        let text = format!(
            "Somebody {what} {name} on {} while you were writing. Nothing of yours is lost: choose which version goes \
             on.",
            self.desk.branch
        );
        let mine = Button::new("use-mine").primary().label("Use my version");
        let theirs = Button::new("use-theirs").label(if gone { "Leave it deleted" } else { "Use theirs" });
        let side = |title: &'static str, list: &Entity<PatchList>| {
            vstack(8.)
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(strong(title))
                .child(div().flex_1().min_h_0().child(list.clone()))
        };
        let [their_diff, my_diff] = &conflict.diffs;
        let both = if window.viewport_size().width < px(1000.) { vstack(16.) } else { hstack(16.).items_stretch() };
        vstack(16.)
            .flex_1()
            .min_h_0()
            .child(
                hstack(12.)
                    .p(px(16.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_attention_muted))
                    .bg(color(p.bg_attention_muted))
                    .child(octicon(Octicon::Alert, p.fg_attention))
                    .child(div().flex_1().min_w_0().child(text))
                    .child(theirs.on_click(cx.listener(|this, _, window, cx| this.use_theirs(window, cx))))
                    .child(mine.on_click(cx.listener(|this, _, window, cx| this.use_mine(window, cx)))),
            )
            .child(
                both.flex_1()
                    .min_h_0()
                    .child(side("What they changed", their_diff))
                    .child(side("What you changed", my_diff)),
            )
    }
}

impl Changes for EditPage {
    fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    fn back(&self) -> Route {
        let Desk { repo, branch, path, folder, .. } = &self.desk;
        let path = if path.is_empty() { folder } else { path };
        Route::Code { repo: repo.clone(), rev: branch.clone(), path: path.clone() }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_changed(cx) {
            self.cancel_now(cx);
            return;
        }
        let view = cx.entity();
        ask_about_draft(name_of(&self.path(cx)), window, cx, move |keep, _, cx| {
            view.update(cx, |this, cx| {
                this.settle(keep, cx);
                this.cancel_now(cx);
            });
        });
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on) = self.on.clone().filter(|_| self.is_ready(cx)) else { return };
        let Ok(path) = self.checked_path(cx) else { return };
        let mut text = self.text(cx);
        // As github.com does it. In a file that was there, the end stays as it is.
        if on.text.is_none() && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let was = Some(self.desk.path.clone()).filter(|was| !was.is_empty() && on.text.is_some());
        let moved = was.as_ref().is_some_and(|was| *was != path);
        let same = moved && text == on.text();
        let says = match &was {
            Some(was) if moved && folder_of(was) == folder_of(&path) => {
                format!("Rename {} to {}", name_of(was), name_of(&path))
            }
            Some(was) if moved => format!("Move {was} to {path}"),
            Some(_) => format!("Update {}", name_of(&path)),
            None => format!("Create {}", name_of(&path)),
        };
        let content = if same { Content::Same } else { Content::Text(with_returns(&text, on.returns)) };
        let file = FileChange { path, was: was.filter(|_| moved), content, mode: on.mode };
        self.save_draft(cx);
        self.open_commit(vec![file], says, window, cx);
    }

    fn done(&mut self, landed: Landed, _: &mut Window, cx: &mut Context<Self>) {
        self.drop_draft(cx);
        let path = self.path(cx);
        // Nothing is left to ask about when the page goes.
        self.on = None;
        self.desk.leave(&landed, path, cx);
    }

    fn moved_on(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.checking = true;
        self.desk.ask(0, cx);
        // Maybe the name was taken meanwhile.
        self.look_at_folder(0, cx);
        cx.notify();
    }
}

impl EditPage {
    /// Keeps what was written for next time, or forgets it.
    fn settle(&mut self, keep: bool, cx: &mut Context<Self>) {
        if keep {
            self.save_draft(cx)
        } else {
            self.drop_draft(cx)
        }
        self.on = None;
    }
}

/// Asks what becomes of text that isn't committed. `then` gets whether to keep it.
fn ask_about_draft(
    name: &str,
    window: &mut Window,
    cx: &mut App,
    then: impl Fn(bool, &mut Window, &mut App) + 'static,
) {
    let name = if name.is_empty() { "the new file".to_string() } else { name.to_string() };
    let then = Rc::new(then);
    window.open_dialog(cx, move |dialog, _, cx| {
        let text =
            format!("You changed {name} and didn't commit it. A draft waits here until you edit the file again.");
        let answer = |id: &'static str, label: &'static str, keep: bool| {
            let then = then.clone();
            Button::new(id).label(label).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                then(keep, window, cx);
            })
        };
        let buttons = hstack(8.)
            .justify_end()
            .child(Button::new("stay").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(answer("discard", "Discard changes", false).danger())
            .child(answer("keep", "Keep the draft", true).primary());
        dialog.title("Keep what you wrote?").w(px(480.)).child(
            vstack(20.).py(px(8.)).child(div().text_color(color(cx.palette().fg_default)).child(text)).child(buttons),
        )
    });
}

impl Focusable for EditPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let editing = self.on.is_some() && self.conflict.is_none() && self.tab == Tab::Edit && self.cannot().is_none();
        match editing {
            true if self.is_new() && self.checked_path(cx).is_err() => self.name.focus_handle(cx),
            true => self.editor.focus_handle(cx),
            false => self.focus.clone(),
        }
    }
}

impl Page for EditPage {
    fn title(&self, cx: &App) -> SharedString {
        let mark = if self.is_changed(cx) { "• " } else { "" };
        format!("{mark}{}", self.desk_route().title()).into()
    }

    fn heading(&self, _: &App) -> SharedString {
        let what = if self.is_new() { "new file" } else { &self.desk.path };
        format!("{} / {what}", self.desk.repo).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.desk_route().icon(), cx.palette().fg_muted)
    }

    fn ask_before_closing(&self, window: &mut Window, cx: &mut Context<Self>, close: CloseTab) -> bool {
        if !self.is_changed(cx) {
            return false;
        }
        let view = cx.entity();
        ask_about_draft(name_of(&self.path(cx)), window, cx, move |keep, window, cx| {
            view.update(cx, |this, cx| this.settle(keep, cx));
            close(window, cx);
        });
        true
    }
}

impl EditPage {
    fn desk_route(&self) -> Route {
        let Desk { repo, branch, path, folder, .. } = &self.desk;
        let (repo, rev) = (repo.clone(), branch.clone());
        match path.is_empty() {
            true => Route::NewFile { repo, rev, folder: folder.clone() },
            false => Route::EditFile { repo, rev, path: path.clone() },
        }
    }
}

impl Render for EditPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        if self.tab == Tab::Changes {
            self.compare(cx);
        }
        let view = cx.weak_entity();
        let retry = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.desk.ask(0, cx);
                cx.notify();
            });
        });
        let page = div()
            .id("edit-page")
            .key_context("ChangeFiles")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &CommitChanges, window, cx| this.commit(window, cx)));
        if let Some(instead) = self.desk.instead(retry, cx) {
            return page.child(instead);
        }
        if let Some(why) = self.cannot() {
            let clone = hub(cx).read(cx).clone_of(&self.desk.repo).map(|c| c.path.join(&self.desk.path));
            let open = clone.map(|file| {
                Button::new("open-in-editor").icon(Octicon::Code).label("Open in editor").on_click(move |_, _, cx| {
                    let editor = hub(cx).read(cx).settings.git.editor.clone();
                    let _ = open_in_editor(&editor, &file, None);
                })
            });
            let sorry = self.desk.sorry(why, Some(("Go back", self.back())), cx);
            let row = div().flex_none().flex().justify_center().pb(px(48.)).children(open);
            return page.child(sorry).child(row);
        }
        let column = page_column(window).max_w_full().flex_1().min_h_0().flex().flex_col().py(px(16.));
        if let Some(conflict) = &self.conflict {
            return page.child(column.child(self.conflict_view(conflict, window, cx)));
        }
        let says = self.says.clone().map(|text| note(Octicon::Info, text, cx));
        let checking = self.checking.then(|| note(Octicon::Sync, "Looking at what changed on GitHub…", cx));
        let notes: Vec<_> = self.desk.fork_note(cx).into_iter().chain(says).chain(checking).collect();
        let frame = vstack(0.)
            .flex_1()
            .min_h_0()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .overflow_hidden()
            .child(self.tabs(cx))
            .child(div().flex_1().min_h_0().child(self.body(cx)))
            .children(self.problems_list(cx));
        page.child(column.gap(px(12.)).child(self.head(window, cx)).children(notes).child(frame))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_draft_comes_back_as_it_was() {
        let on = Version { text: Some("a\n".into()), id: "1".into(), commit: "c".into(), mode: None, returns: true };
        let draft = Draft { path: "docs/a.md".into(), text: "b\n".into(), on, seeded: false };
        let saved = serde_json::to_string(&Some(&draft)).unwrap();
        assert_eq!(serde_json::from_str::<Option<Draft>>(&saved).unwrap(), Some(draft));
    }
}
