//! The form that writes a release: tag, notes, files, and who sees it.

use github::code::{Release, TagItem};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::Change;
use sync::{
    Action, Priority, Want, code as wants,
    releases::{self, NewFile, ReleaseChange, Save, is_tag_name, next_tags},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Input, InputEvent, InputState, Octicon, WindowExt,
    color, octicon,
};

use super::{
    Field, ask_for, can_write,
    files::{choose_files, new_files},
};
use crate::{
    How, Page, Route,
    bits::{heading, hstack, icon_button, vstack},
    code::{FRESH, format_bytes, state_box},
    editor::MarkdownEditor,
    hub,
    page::CloseTab,
    picker::{Picker, PickerEvent, PickerFooter, PickerItem, PickerVisual},
    repos::{Submit, field_label, form, outcome, small_note, trouble},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Tag,
    /// The tag that the generated notes start from.
    Since,
    Discussion,
}

pub struct EditReleasePage {
    account: u64,
    repo: String,
    /// The tag in the address. `None` for a new one.
    old_tag: Option<String>,
    /// The release as it is on GitHub, once it's here.
    release: Option<Release>,
    all: Vec<Release>,
    tags: Vec<String>,
    tag: Entity<InputState>,
    target: Entity<InputState>,
    name: Entity<InputState>,
    notes: Entity<MarkdownEditor>,
    since: Option<String>,
    discussion: Option<String>,
    prerelease: bool,
    latest: bool,
    files: Vec<NewFile>,
    picker: Option<(Choice, Entity<Picker>)>,
    generating: bool,
    asked: Option<u64>,
    /// GitHub has all of it, so nothing is lost when the page goes.
    saved: bool,
    error: Option<String>,
    focus: FocusHandle,
}

impl EditReleasePage {
    pub fn new(
        account: u64,
        repo: String,
        old_tag: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, _) if *account == this.account => this.read(window, cx),
            Change::Outbox(account) if *account == this.account => this.look(cx),
            _ => {}
        })
        .detach();
        let field = |hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let (tag, target, name) = (field("v1.0.0", window, cx), field("main", window, cx), field("", window, cx));
        let notes =
            cx.new(|cx| MarkdownEditor::new(account, repo.clone(), "Describe this release", "", (10, 28), window, cx));
        let mut this = Self {
            account,
            repo,
            latest: old_tag.is_none(),
            old_tag,
            release: None,
            all: vec![],
            tags: vec![],
            tag,
            target,
            name,
            notes,
            since: None,
            discussion: None,
            prerelease: false,
            files: vec![],
            picker: None,
            generating: false,
            asked: None,
            saved: false,
            error: None,
            focus: cx.focus_handle(),
        };
        this.ask(FRESH, cx);
        this.read(window, cx);
        this
    }

    fn ask(&self, max_age: u64, cx: &App) {
        let mut list = vec![
            wants::repository(&self.repo),
            wants::releases(&self.repo),
            wants::tags(&self.repo),
            releases::categories(&self.repo),
        ];
        list.extend(self.old_tag.as_ref().map(|tag| releases::release(&self.repo, tag)));
        for want in list {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
        }
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub_now = hub(cx).read(cx);
        let store = &hub_now.store;
        if let Ok(Some(tags)) = store.list::<TagItem>(self.account, &wants::tags(&self.repo).key()) {
            self.tags = tags.into_iter().map(|t| t.name).collect();
        }
        if let Ok(Some(all)) = store.list::<Release>(self.account, &wants::releases(&self.repo).key()) {
            self.all = all;
        }
        let branch = hub_now
            .saved::<github::models::Repository>(self.account, &wants::repository(&self.repo))
            .map(|r| r.default_branch.clone())
            .unwrap_or_default();
        if self.release.is_none()
            && let Some(tag) = &self.old_tag
        {
            let one = store.page_as(self.account, &releases::release(&self.repo, tag).key()).ok().flatten();
            let found: Option<Release> = self.all.iter().find(|r| r.tag_name == *tag).cloned().or(one);
            // What the user writes from here on isn't replaced by a later answer.
            if let Some(release) = found.filter(|r| r.id > 0) {
                let newest = self.all.iter().find(|r| !r.draft && !r.prerelease).map(|r| r.id);
                (self.prerelease, self.latest) = (release.prerelease, newest == Some(release.id) || release.draft);
                let set = |input: &Entity<InputState>, text: String, window: &mut Window, cx: &mut Context<Self>| {
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                };
                set(&self.tag, release.tag_name.clone(), window, cx);
                set(&self.target, release.target_commitish.clone(), window, cx);
                set(&self.name, release.name.clone().unwrap_or_default(), window, cx);
                let body = release.body.clone().unwrap_or_default();
                self.notes.update(cx, |notes, cx| notes.set_value(body, window, cx));
                self.release = Some(release);
            }
        }
        if !branch.is_empty()
            && self.target.read(cx).value().is_empty()
            && !self.target.focus_handle(cx).is_focused(window)
        {
            self.target.update(cx, |input, cx| input.set_value(branch, window, cx));
        }
        cx.notify();
    }

    fn text(&self, input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().trim().to_string()
    }

    fn is_public(&self) -> bool {
        self.release.as_ref().is_some_and(|r| !r.draft)
    }

    /// What is wrong with the tag, if something is typed.
    fn wrong_tag(&self, tag: &str) -> Option<String> {
        let mine = self.release.as_ref().map(|r| r.id);
        match tag {
            "" => None,
            tag if !is_tag_name(tag) => Some("Git doesn't take this name for a tag.".into()),
            tag if self.all.iter().any(|r| r.tag_name == tag && Some(r.id) != mine) => {
                Some(format!("There is a release of {tag} already."))
            }
            _ => None,
        }
    }

    fn is_ready(&self, cx: &App) -> bool {
        let tag = self.text(&self.tag, cx);
        let new_tag = !self.tags.contains(&tag);
        !tag.is_empty()
            && self.wrong_tag(&tag).is_none()
            && !(new_tag && self.text(&self.target, cx).is_empty())
            && self.asked.is_none()
            && (self.old_tag.is_none() || self.release.is_some())
    }

    fn save(&self, publish: bool, cx: &App) -> Save {
        let tag = self.text(&self.tag, cx);
        Save {
            release: self.release.as_ref().map(|r| r.id),
            old_tag: self.release.as_ref().map(|r| r.tag_name.clone()).unwrap_or_default(),
            was_public: self.is_public(),
            target: (!self.tags.contains(&tag)).then(|| self.text(&self.target, cx)),
            tag,
            name: self.text(&self.name, cx),
            body: self.notes.read(cx).value(cx).to_string(),
            publish: publish || self.is_public(),
            prerelease: self.prerelease,
            latest: self.latest && !self.prerelease,
            discussion: self.discussion.clone(),
            files: self.files.clone(),
            // The engine knows.
            waits: false,
        }
    }

    fn send(&mut self, publish: bool, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        let change = ReleaseChange::Save(Box::new(self.save(publish, cx)));
        self.error = None;
        match hub(cx).read(cx).engine.create(self.account, Action::Release { repo: self.repo.clone(), change }) {
            Ok(id) => self.asked = Some(id),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Asks once: everybody who watches the repository hears about it.
    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        if self.is_public() {
            self.send(true, cx);
            return;
        }
        let (tag, view) = (self.text(&self.tag, cx), cx.weak_entity());
        let makes = if self.tags.contains(&tag) { "" } else { "It makes the tag, too. " };
        let waits = if self.files.is_empty() { "" } else { " It goes out once its files are up." };
        let text = format!("{makes}Whoever watches {} hears about it.{waits}", self.repo);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(format!("Publish {tag}?"))
                .description(text.clone())
                .show_cancel(true)
                .ok_text("Publish")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.send(true, cx));
                    true
                })
        });
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        match self.asked.and_then(|id| outcome(self.account, id, cx)) {
            None => return,
            Some(Ok(_)) => {
                let route = Route::Release { repo: self.repo.clone(), tag: self.text(&self.tag, cx) };
                let account = self.account;
                (self.asked, self.saved) = (None, true);
                hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
            }
            Some(Err(why)) => (self.asked, self.error) = (None, Some(why)),
        }
        cx.notify();
    }

    fn generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tag, target) = (self.text(&self.tag, cx), self.text(&self.target, cx));
        let target = (!self.tags.contains(&tag) && !target.is_empty()).then_some(&*target);
        let engine = &hub(cx).read(cx).engine;
        let answer = engine.generate_notes(self.account, &self.repo, &tag, target, self.since.as_deref());
        (self.generating, self.error) = (true, None);
        cx.spawn_in(window, async move |this, cx| {
            let said = answer.recv().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.generating = false;
                match said {
                    Ok(Ok(notes)) => {
                        let before = this.notes.read(cx).value(cx).trim_end().to_string();
                        // Nothing the user wrote goes away.
                        let gap = if before.is_empty() { "" } else { "\n\n" };
                        let text = format!("{before}{gap}{}", notes.body);
                        this.notes.update(cx, |editor, cx| editor.set_value(text, window, cx));
                        if this.text(&this.name, cx).is_empty() {
                            this.name.update(cx, |input, cx| input.set_value(notes.name, window, cx));
                        }
                    }
                    Ok(Err(why)) => this.error = Some(why),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn categories(&self, cx: &App) -> Vec<String> {
        let saved = hub(cx).read(cx).saved::<Value>(self.account, &releases::categories(&self.repo));
        saved.map(|answer| releases::category_names(&answer)).unwrap_or_default()
    }

    fn open_picker(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some_and(|(open, _)| open == choice) {
            cx.notify();
            return;
        }
        let (title, hint, names, icon) = match choice {
            Choice::Tag => ("Existing tags", "Find a tag", self.tags.clone(), Octicon::Tag),
            Choice::Since => ("Changes since", "Find a tag", self.tags.clone(), Octicon::Tag),
            Choice::Discussion => ("Category", "Find a category", self.categories(cx), Octicon::CommentDiscussion),
        };
        let item =
            |name: String| PickerItem { id: name.clone(), title: name, detail: None, visual: PickerVisual::Icon(icon) };
        let items = names.into_iter().map(item).collect();
        let none = match choice {
            Choice::Tag => None,
            Choice::Since => Some("The release before"),
            Choice::Discussion => Some("No discussion"),
        };
        let none = none.map(|label| PickerFooter { label: label.into(), icon: None });
        let picker = cx.new(|cx| Picker::new(title, hint, false, items, vec![], window, cx).with_footer(none));
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            this.picker = None;
            let chosen = match event {
                PickerEvent::Close(chosen) => chosen.first().cloned(),
                PickerEvent::Footer => None,
            };
            let kept = chosen.is_none() && matches!(event, PickerEvent::Close(_));
            match (choice, chosen) {
                // Closed without a choice.
                _ if kept => {}
                (Choice::Tag, Some(tag)) => this.tag.update(cx, |input, cx| input.set_value(tag, window, cx)),
                (Choice::Tag, None) => {}
                (Choice::Since, chosen) => this.since = chosen,
                (Choice::Discussion, chosen) => this.discussion = chosen,
            }
            cx.notify();
        })
        .detach();
        self.picker = Some((choice, picker));
        cx.notify();
    }

    fn choose(&self, choice: Choice, id: &'static str, label: String, cx: &mut Context<Self>) -> Div {
        let button = Button::new(id).label(label).dropdown_caret(true).max_w(px(260.));
        let button = button.on_click(cx.listener(move |this, _, window, cx| this.open_picker(choice, window, cx)));
        let picker =
            self.picker.as_ref().filter(|(open, _)| *open == choice).map(|(_, picker)| {
                deferred(div().absolute().top(px(36.)).left_0().child(picker.clone())).with_priority(2)
            });
        div().relative().flex_none().child(button).children(picker)
    }

    fn tag_part(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let tag = self.text(&self.tag, cx);
        let known = self.tags.contains(&tag);
        let says = match (self.wrong_tag(&tag), tag.as_str()) {
            (Some(why), _) => div().text_size(px(12.)).text_color(color(p.fg_danger)).child(why),
            (None, "") => small_note("The next one could be", cx),
            (None, _) if known => small_note("This tag is there. The release is about its commit.", cx),
            (None, tag) => small_note(format!("Makes the tag {tag} when the release is published."), cx),
        };
        let next = next_tags(self.tags.iter().map(String::as_str)).into_iter().enumerate().map(|(i, tag)| {
            let value = tag.clone();
            Button::new(("next", i)).xsmall().label(tag).on_click(cx.listener(move |this, _, window, cx| {
                this.tag.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
                cx.notify();
            }))
        });
        let next: Vec<_> = next.collect();
        let row = hstack(8.)
            .child(div().w(px(260.)).child(Input::new(&self.tag).aria_label("Tag")))
            .when(!self.tags.is_empty(), |d| d.child(self.choose(Choice::Tag, "tags", "Choose a tag".into(), cx)));
        let says = hstack(8.).child(says).when(tag.is_empty(), |d| d.children(next));
        let target = (!tag.is_empty() && !known).then(|| {
            vstack(6.)
                .child(field_label("Branch or commit", true, cx))
                .child(div().w(px(260.)).child(Input::new(&self.target).aria_label("Branch or commit")))
        });
        vstack(16.).child(vstack(6.).child(field_label("Tag", true, cx)).child(row).child(says)).children(target)
    }

    fn files_part(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let rows = self.files.iter().enumerate().map(|(i, file)| {
            let size = file.path.metadata().map_or(0, |m| m.len());
            let view = cx.weak_entity();
            let name = file.name.clone();
            let rename = icon_button(("rename", i), Octicon::Pencil, "Rename", p).on_click(move |_, window, cx| {
                let view = view.clone();
                let go = move |values: &[String], cx: &mut App| {
                    let name = sync::transfers::name_on_github(&values[0]);
                    if name.is_empty() {
                        return Some("A file needs a name.");
                    }
                    let _ = view.update(cx, |this, cx| {
                        if let Some(file) = this.files.get_mut(i) {
                            file.name = name;
                        }
                        cx.notify();
                    });
                    None
                };
                let fields = vec![Field { label: "Name", hint: "app.zip", value: name.clone() }];
                ask_for("Rename the file", "Rename", fields, go, window, cx);
            });
            let remove = icon_button(("remove", i), Octicon::X, "Leave this file out", p).on_click(cx.listener(
                move |this, _, _, cx| {
                    if i < this.files.len() {
                        this.files.remove(i);
                    }
                    cx.notify();
                },
            ));
            hstack(8.)
                .px(px(12.))
                .h(px(40.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(octicon(Octicon::File, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
                .child(small_note(format_bytes(size), cx).flex_none())
                .child(rename)
                .child(remove)
        });
        let rows: Vec<_> = rows.collect();
        let view = cx.weak_entity();
        let add = Button::new("add-files").icon(Octicon::Plus).label("Add files").on_click(move |_, _, cx| {
            let view = view.clone();
            choose_files(cx, move |files, cx| {
                let _ = view.update(cx, |this, cx| this.add(files, cx));
            });
        });
        let hint = "Or drop them here. GitHub takes files under 2 GB.";
        vstack(6.).child(field_label("Files", false, cx)).child(
            vstack(0.)
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(color(p.border_accent_emphasis)))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add(new_files(paths.paths()), cx)))
                .children(rows)
                .child(hstack(12.).p(px(12.)).child(add).child(small_note(hint, cx))),
        )
    }

    fn add(&mut self, files: Vec<NewFile>, cx: &mut Context<Self>) {
        for file in files {
            // The later one with the same name wins, as GitHub takes only one.
            self.files.retain(|f| f.name != file.name);
            self.files.push(file);
        }
        cx.notify();
    }

    /// Whether closing now loses something that was written.
    fn would_lose(&self, cx: &App) -> bool {
        self.asked.is_none() && !self.saved && self.is_changed(cx)
    }

    fn is_changed(&self, cx: &App) -> bool {
        let old = self.release.as_ref();
        let body = old.and_then(|r| r.body.clone()).unwrap_or_default();
        let name = old.and_then(|r| r.name.clone()).unwrap_or_default();
        !self.files.is_empty()
            || self.notes.read(cx).value(cx).trim() != body.trim()
            || self.text(&self.name, cx) != name.trim()
    }
}

impl Focusable for EditReleasePage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // The frame is all there is until the release arrived.
        let has_form = self.old_tag.is_none() || self.release.is_some();
        if has_form { self.tag.focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Page for EditReleasePage {
    fn title(&self, _: &App) -> SharedString {
        Route::EditRelease { repo: self.repo.clone(), tag: self.old_tag.clone() }.title().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Tag, cx.palette().fg_muted)
    }

    fn ask_before_closing(&self, window: &mut Window, cx: &mut Context<Self>, close: CloseTab) -> bool {
        if !self.would_lose(cx) {
            return false;
        }
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let close = close.clone();
            dialog
                .title("Close without saving?")
                .description("What you wrote about this release goes away. Save it as a draft to keep it.")
                .show_cancel(true)
                .ok_text("Close")
                .on_ok(move |_, window, cx| {
                    close(window, cx);
                    true
                })
        });
        true
    }
}

impl Render for EditReleasePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let frame = |inner: AnyElement, focus: &FocusHandle| {
            div().id("release-form").track_focus(focus).size_full().bg(color(p.bg_default)).child(inner)
        };
        if let Some(tag) = self.old_tag.as_ref().filter(|_| self.release.is_none()) {
            let want: Want = releases::release(&self.repo, tag);
            let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
            let view = cx.weak_entity();
            let retry = std::rc::Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.ask(0, cx));
            });
            return frame(state_box(self.account, &state, "There is no such release.", retry, cx), &self.focus);
        }
        let locked = self.release.as_ref().is_some_and(|r| r.immutable);
        let known = hub(cx)
            .read(cx)
            .saved::<github::models::Repository>(self.account, &wants::repository(&self.repo))
            .is_some();
        if locked || known && !can_write(self.account, &self.repo, cx) {
            let text = if locked {
                "This release is locked. Nobody can change it."
            } else {
                "Only people who can push to this repository can write releases."
            };
            let text = div().p(px(32.)).text_color(color(p.fg_muted)).child(text);
            return frame(text.into_any_element(), &self.focus);
        }
        let public = self.is_public();
        let (ready, busy) = (self.is_ready(cx), self.asked.is_some());
        let title = match (&self.old_tag, public) {
            (None, _) => "New release".to_string(),
            (Some(tag), true) => format!("Edit the release {tag}"),
            (Some(tag), false) => format!("Edit the draft {tag}"),
        };
        let since = self.since.clone().unwrap_or_else(|| "The release before".into());
        let has_tag = !self.text(&self.tag, cx).is_empty() && self.wrong_tag(&self.text(&self.tag, cx)).is_none();
        let generate = Button::new("generate").label("Generate notes").loading(self.generating);
        let generate = generate
            .disabled(!has_tag || self.generating)
            .on_click(cx.listener(|this, _, window, cx| this.generate(window, cx)));
        let generate = hstack(8.)
            .child(generate)
            .child(small_note("from the pull requests since", cx).flex_none())
            .child(self.choose(Choice::Since, "since", since, cx));
        let check = |id: &'static str, label: &'static str, on: bool| Checkbox::new(id).label(label).checked(on);
        let pre = check("prerelease", "Pre-release: not ready for everybody yet", self.prerelease);
        let pre = pre.on_change(cx.listener(|this, on: &bool, _, cx| {
            this.prerelease = *on;
            cx.notify();
        }));
        let latest = check("latest", "Latest: the one to take", self.latest && !self.prerelease);
        let latest = latest.disabled(self.prerelease).on_change(cx.listener(|this, on: &bool, _, cx| {
            this.latest = *on;
            cx.notify();
        }));
        let discussion = (!public && !self.categories(cx).is_empty()).then(|| {
            let label = self.discussion.clone().unwrap_or_else(|| "No discussion".into());
            let choose = self.choose(Choice::Discussion, "discussion", label, cx);
            vstack(6.).child(field_label("Discussion about it", false, cx)).child(hstack(0.).child(choose))
        });
        let go = if public { "Update release" } else { "Publish release" };
        let go = Button::new("publish").primary().label(go).loading(busy).disabled(!ready || busy);
        let draft = Button::new("draft").label("Save draft").disabled(!ready || busy);
        let buttons = hstack(8.)
            .child(go.on_click(cx.listener(|this, _, window, cx| this.publish(window, cx))))
            .when(!public, |d| d.child(draft.on_click(cx.listener(|this, _, _, cx| this.send(false, cx)))));
        let inner = vstack(24.)
            .child(heading(title))
            .child(self.tag_part(cx))
            .child(
                vstack(6.)
                    .child(field_label("Title", false, cx))
                    .child(Input::new(&self.name).aria_label("Title of the release")),
            )
            .child(vstack(8.).child(field_label("Notes", false, cx)).child(generate).child(self.notes.clone()))
            .child(self.files_part(cx))
            .child(vstack(8.).child(pre).child(latest))
            .children(discussion)
            .children(self.error.clone().map(|e| trouble(e, cx)))
            .child(buttons);
        let inner = form("release-form-page", &self.focus, window, cx, inner)
            .track_scroll(self.notes.read(cx).scroll())
            .on_action(cx.listener(|this, _: &Submit, window, cx| this.publish(window, cx)));
        frame(inner.into_any_element(), &self.focus.clone())
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{self, Opened};

    #[gpui_kit::test]
    fn a_saved_release_goes_without_a_question(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let _github = testing::demo(dir.path(), cx);
        let window = Opened::new(cx, |window, cx| EditReleasePage::new(1, "acme/rocket".into(), None, window, cx));
        window.update(cx, |page, window, cx| {
            assert!(!page.would_lose(cx));
            page.tag.update(cx, |tag, cx| tag.set_value("v99.0.0", window, cx));
            page.target.update(cx, |target, cx| target.set_value("main", window, cx));
            page.name.update(cx, |name, cx| name.set_value("Ninety-nine", window, cx));
            assert!(page.would_lose(cx));
        });
        testing::until(cx, "a form that can be sent", |cx| window.update(cx, |page, _, cx| page.is_ready(cx)));
        window.update(cx, |page, _, cx| page.send(false, cx));
        testing::until(cx, "the saved release", |cx| window.update(cx, |page, _, _| page.asked.is_none()));
        window.update(cx, |page, _, cx| {
            assert_eq!(page.error, None);
            assert!(page.is_changed(cx) && !page.would_lose(cx));
        });
    }
}
