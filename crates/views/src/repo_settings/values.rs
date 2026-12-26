//! Lists of secrets and variables, and the dialogs that change them. A repository and its
//! environments show the same.
//!
//! What is typed as a secret leaves this module once, on its way to GitHub. The field is thrown
//! away at that moment, whether GitHub takes the secret or not.

use std::collections::HashMap;

use github::automation::{SecretInfo, Variable};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use sync::{
    Want,
    automation::{self, Change, EnvFile, Hidden, Kind, Place, Saved},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Textarea, TextareaState,
    WindowExt, color, octicon, time,
};

use crate::{
    bits::{hstack, strong, tag, vstack},
    hub,
    insights::{Part, card, missing},
    refused,
    repos::{field_label, small_note, trouble},
};

fn field(kind: Kind) -> &'static str {
    if kind == Kind::Secret { "secrets" } else { "variables" }
}

fn word(kind: Kind) -> &'static str {
    if kind == Kind::Secret { "secret" } else { "variable" }
}

fn counted(n: usize, kind: Kind) -> String {
    if n == 1 { format!("1 {}", word(kind)) } else { format!("{n} {}", field(kind)) }
}

/// Asks for these again, because they changed.
pub(super) fn renew(account: u64, wants: Vec<Want>, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    for want in wants {
        engine.renew(account, want);
    }
}

/// One line of a list. A secret has no value here, and nowhere else.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    name: String,
    value: Option<String>,
    updated: String,
}

fn read(account: u64, want: &Want, kind: Kind, cx: &App) -> Option<Vec<Line>> {
    let store = &hub(cx).read(cx).store;
    Some(match kind {
        Kind::Secret => automation::saved::<SecretInfo>(store, account, want, field(kind))?
            .into_iter()
            .map(|s| Line { name: s.name, value: None, updated: s.updated_at })
            .collect(),
        Kind::Variable => automation::saved::<Variable>(store, account, want, field(kind))?
            .into_iter()
            .map(|v| Line { name: v.name, value: Some(v.value), updated: v.updated_at })
            .collect(),
    })
}

fn has(list: &[Line], name: &str) -> bool {
    list.iter().any(|line| line.name.eq_ignore_ascii_case(name))
}

/// Which workflows name each secret and variable.
#[derive(Debug, Default)]
struct Uses {
    files: HashMap<(Kind, String), Vec<String>>,
    /// Whether "nobody" can be said: all workflows are here, and none takes everything.
    sure: [bool; 2],
}

impl Uses {
    fn of(texts: Option<Vec<(String, String)>>, lists: [(Kind, &[Line]); 2]) -> Self {
        let Some(texts) = texts else { return Self::default() };
        let mut files = HashMap::new();
        for (kind, line) in lists.iter().flat_map(|(kind, list)| list.iter().map(|line| (*kind, line))) {
            let names = texts.iter().filter(|(_, text)| automation::names(text, kind, &line.name));
            files.insert((kind, line.name.clone()), names.map(|(file, _)| file.clone()).collect());
        }
        let sure =
            [Kind::Secret, Kind::Variable].map(|k| !texts.iter().any(|(_, text)| automation::takes_all(text, k)));
        Self { files, sure }
    }

    fn files(&self, kind: Kind, name: &str) -> &[String] {
        self.files.get(&(kind, name.to_string())).map_or(&[], Vec::as_slice)
    }

    /// What to say about it, and whether nobody uses it.
    fn words(&self, kind: Kind, name: &str) -> Option<(String, bool)> {
        match self.files(kind, name) {
            [] => self.sure[usize::from(kind == Kind::Variable)].then(|| ("No workflow names it".into(), true)),
            [one] => Some((format!("Used in {one}"), false)),
            [one, two] => Some((format!("Used in {one} and {two}"), false)),
            [one, rest @ ..] => Some((format!("Used in {one} and {} more", rest.len()), false)),
        }
    }
}

/// The secrets and variables of one place, read from the saved answers.
pub(super) struct Values {
    account: u64,
    repo: String,
    place: Place,
    /// Whether variables exist there at all.
    variables: bool,
    /// Whether workflows use them.
    workflows: bool,
    /// Where the same names may exist too, and then don't count, with what that is called.
    above: Option<(Place, bool, &'static str)>,
    lists: [Option<Vec<Line>>; 2],
    above_lists: [Vec<Line>; 2],
    uses: Uses,
}

impl Values {
    pub fn of_repo(account: u64, repo: &str, user: automation::User) -> Self {
        let place = Place::repo(repo, user);
        // GitHub only tells which ones of the organization arrive for users that have variables.
        let above = user.has_variables().then(|| (place.clone(), true, "the organization"));
        let workflows = user == automation::User::Actions;
        Self::new(account, repo, place, user.has_variables(), workflows, above)
    }

    /// Those that only jobs for one environment get.
    pub fn of_environment(account: u64, repo: &str, name: &str) -> Self {
        let above = Some((Place::repo(repo, automation::User::Actions), false, "the repository"));
        Self::new(account, repo, Place::environment(repo, name), true, true, above)
    }

    fn new(
        account: u64,
        repo: &str,
        place: Place,
        variables: bool,
        workflows: bool,
        above: Option<(Place, bool, &'static str)>,
    ) -> Self {
        Self {
            account,
            repo: repo.into(),
            place,
            variables,
            workflows,
            above,
            lists: [None, None],
            above_lists: [vec![], vec![]],
            uses: Uses::default(),
        }
    }

    fn kinds(&self) -> &'static [Kind] {
        if self.variables { &[Kind::Secret, Kind::Variable] } else { &[Kind::Secret] }
    }

    fn above_want(&self, kind: Kind) -> Option<Want> {
        self.above.as_ref().map(|(place, org, _)| if *org { place.from_org(kind) } else { place.list(kind) })
    }

    pub fn wants(&self) -> Vec<Want> {
        let mut all: Vec<_> = self.kinds().iter().map(|kind| self.place.list(*kind)).collect();
        all.extend(self.kinds().iter().filter_map(|kind| self.above_want(*kind)));
        all.extend(self.workflows.then(|| automation::workflows(&self.repo)));
        all
    }

    pub fn reload(&mut self, cx: &App) {
        for (i, kind) in [Kind::Secret, Kind::Variable].into_iter().enumerate() {
            self.lists[i] = read(self.account, &self.place.list(kind), kind, cx);
            let above = self.above_want(kind).and_then(|want| read(self.account, &want, kind, cx));
            self.above_lists[i] = above.unwrap_or_default();
        }
        let answer = hub(cx).read(cx).saved::<Value>(self.account, &automation::workflows(&self.repo));
        let texts = answer.filter(|_| self.workflows).and_then(|answer| automation::workflow_texts(&answer));
        let list = |i: usize| self.lists[i].as_deref().unwrap_or_default();
        self.uses = Uses::of(texts, [(Kind::Secret, list(0)), (Kind::Variable, list(1))]);
    }

    fn row(&self, kind: Kind, line: &Line, cx: &App) -> Div {
        let p = cx.palette();
        let (account, place, name) = (self.account, self.place.clone(), line.name.clone());
        let mut about = vec![format!("Updated {}", time::ago(&line.updated, time::now()))];
        let used = self.uses.words(kind, &name);
        about.extend(used.as_ref().filter(|(_, nobody)| !nobody).map(|(words, _)| words.clone()));
        let unused = used.filter(|(_, nobody)| *nobody);
        let unused = unused.map(|(words, _)| tag(words, p.fg_attention, p.border_default).flex_none());
        let covers = self.above.as_ref().filter(|_| has(&self.above_lists[usize::from(kind == Kind::Variable)], &name));
        let covers = covers.map(|(_, _, whose)| {
            small_note(format!("Counts here instead of the {} of {whose} with the same name.", word(kind)), cx)
        });
        let value = line.value.clone().map(|value| {
            let one = crate::bits::one_line(&value);
            div().text_size(px(12.)).font_family(cx.look().code_font.clone()).truncate().child(one)
        });
        let words = vstack(2.)
            .flex_1()
            .min_w_0()
            .child(hstack(8.).flex_wrap().child(strong(name.clone())).children(unused))
            .children(value)
            .child(small_note(about.join(" · "), cx))
            .children(covers);

        let label = SharedString::from(format!("Change {name}"));
        let change = Button::new(label.clone()).icon(Octicon::Pencil).ghost().accessibility_label(label);
        let (at, whose, value) = (place.clone(), name.clone(), line.value.clone().unwrap_or_default());
        let change = change.on_click(move |_, window, cx| {
            let known = Known::This { name: whose.clone(), value: value.clone() };
            edit(account, at.clone(), kind, known, window, cx);
        });
        let label = SharedString::from(format!("Delete {name}"));
        let away = Button::new(label.clone()).icon(Octicon::Trash).ghost().accessibility_label(label);
        let files = self.uses.files(kind, &name).join(", ");
        let away = away.on_click(move |_, window, cx| {
            let mut lines = vec![match kind {
                Kind::Secret => "Its value can't be read or brought back, not even by you.".to_string(),
                Kind::Variable => "Its value is gone.".to_string(),
            }];
            if !files.is_empty() {
                lines.push(format!("These workflows name it, and get an empty text instead: {files}"));
            }
            let change = Change::Drop { place: place.clone(), kind, name: name.clone() };
            ask(format!("Delete {name}?"), lines, "Delete", account, change, None, window, cx);
        });
        hstack(12.)
            .py(px(10.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .child(octicon(if kind == Kind::Secret { Octicon::Key } else { Octicon::Tag }, p.fg_muted).flex_none())
            .child(words)
            .child(hstack(4.).flex_none().child(change).child(away))
    }

    fn list<P: Part>(&self, part: &P, kind: Kind, about: &'static str, cx: &Context<P>) -> AnyElement {
        let want = self.place.list(kind);
        let Some(list) = &self.lists[usize::from(kind == Kind::Variable)] else {
            return missing(part, &want, "GitHub doesn't offer this here.", cx);
        };
        let (account, place) = (self.account, self.place.clone());
        let names: Vec<String> = list.iter().map(|line| line.name.clone()).collect();
        let new = if kind == Kind::Secret { "New secret" } else { "New variable" };
        let add = {
            let (place, names) = (place.clone(), names.clone());
            Button::new(new).primary().label(new).on_click(move |_, window, cx| {
                edit(account, place.clone(), kind, Known::Others(names.clone()), window, cx);
            })
        };
        let label = if kind == Kind::Secret { "Add secrets from .env" } else { "Add variables from .env" };
        let many = Button::new(label).label(label).on_click(move |_, window, cx| {
            paste(account, place.clone(), kind, names.clone(), window, cx);
        });
        let none = list.is_empty().then(|| small_note("There are none yet.", cx));
        let title = if kind == Kind::Secret { "Secrets" } else { "Variables" };
        card(title, about, cx)
            .child(hstack(8.).flex_wrap().child(add).child(many))
            .children(none)
            .children(list.iter().map(|line| self.row(kind, line, cx)))
            .into_any_element()
    }

    /// What arrives from the organization.
    fn inherited(&self, cx: &App) -> Option<Div> {
        let (_, _, whose) = self.above.as_ref().filter(|(_, org, _)| *org)?;
        let p = cx.palette();
        let rows = [Kind::Secret, Kind::Variable].into_iter().enumerate().flat_map(|(i, kind)| {
            let own = self.lists[i].as_deref().unwrap_or_default();
            self.above_lists[i].iter().map(move |line| {
                let covered = has(own, &line.name);
                let about = match (covered, &line.value) {
                    (true, _) => format!("Doesn't count: this repository has its own {} of that name.", word(kind)),
                    (false, Some(value)) => format!("Variable · {}", crate::bits::one_line(value)),
                    (false, None) => "Secret".into(),
                };
                let words = vstack(2.).flex_1().min_w_0().child(strong(line.name.clone())).child(small_note(about, cx));
                let row = hstack(12.).py(px(10.)).border_t_1().border_color(color(p.border_muted));
                row.child(octicon(Octicon::Lock, p.fg_muted).flex_none()).child(words)
            })
        });
        let rows: Vec<_> = rows.collect();
        let about = "They are changed in its settings, and reach this repository too.";
        (!rows.is_empty()).then(|| card(format!("From {whose}"), about, cx).children(rows))
    }

    pub fn shown<P: Part>(&self, part: &P, about: [&'static str; 2], cx: &Context<P>) -> Div {
        vstack(24.)
            .child(self.list(part, Kind::Secret, about[0], cx))
            .children(self.variables.then(|| self.list(part, Kind::Variable, about[1], cx)))
            .children(self.inherited(cx))
    }
}

/// What a dialog for one value starts from.
enum Known {
    /// A new one, beside these names.
    Others(Vec<String>),
    This {
        name: String,
        value: String,
    },
}

enum Step {
    Ask,
    Busy,
    Refused(Vec<(String, String)>),
}

struct Edit {
    account: u64,
    place: Place,
    kind: Kind,
    name: Entity<InputState>,
    /// The name of one that exists. It stays.
    fixed: Option<String>,
    others: Vec<String>,
    value: Entity<TextareaState>,
    step: Step,
}

fn edit(account: u64, place: Place, kind: Kind, known: Known, window: &mut Window, cx: &mut App) {
    let title = match &known {
        Known::Others(_) => format!("New {}", word(kind)),
        Known::This { name, .. } => format!("Change {name}"),
    };
    let view = cx.new(|cx| Edit::new(account, place, kind, known, window, cx));
    show(title, view, |edit| matches!(edit.step, Step::Busy), window, cx);
}

/// A dialog that a stray click or the Return key doesn't close.
pub(super) fn show<V: Render>(title: String, view: Entity<V>, busy: fn(&V) -> bool, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = busy(view.read(cx));
        let dialog = dialog.on_ok(|_, _, _| false).close_button(!busy).overlay_closable(false).keyboard(!busy);
        dialog.title(title.clone()).w(px(560.)).child(view.clone())
    });
}

pub(super) fn cancel(busy: bool) -> Button {
    Button::new("value-cancel").label("Cancel").disabled(busy).on_click(|_, window, cx| window.close_dialog(cx))
}

/// Said where a secret is typed in.
fn promise(cx: &App) -> Div {
    let words = ui::mac!(
        "Encrypted on this Mac and sent at once, so this needs a connection. Oxel keeps nothing of it, and \
                 nobody can read it afterwards."
    );
    small_note(words, cx)
}

fn failures(failed: &[(String, String)], kind: Kind, cx: &App) -> Div {
    let again = "Nothing of what you typed was kept, so it has to be entered again.";
    vstack(8.)
        .children(
            failed.iter().map(|(name, why)| {
                trouble(format!("{name} wasn't saved. {}", refused::sentence(&refused::why(why))), cx)
            }),
        )
        .children((kind == Kind::Secret).then(|| small_note(again, cx)))
}

impl Edit {
    fn new(account: u64, place: Place, kind: Kind, known: Known, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (fixed, others, now) = match known {
            Known::Others(names) => (None, names, String::new()),
            Known::This { name, value } => (Some(name), vec![], value),
        };
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("NAME_OF_IT"));
        cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let value = Self::field(now, window, cx);
        match &fixed {
            Some(_) => value.update(cx, |value, cx| value.focus(window, cx)),
            None => name.update(cx, |name, cx| name.focus(window, cx)),
        }
        Self { account, place, kind, name, fixed, others, value, step: Step::Ask }
    }

    fn field(now: String, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let value = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 12).default_value(now));
        cx.subscribe(&value, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        value
    }

    fn named(&self, cx: &App) -> String {
        self.fixed.clone().unwrap_or_else(|| self.name.read(cx).value().trim().to_ascii_uppercase())
    }

    /// What is wrong with the name, while it's typed.
    fn wrong(&self, cx: &App) -> Option<String> {
        let name = self.named(cx);
        if self.others.iter().any(|other| other.eq_ignore_ascii_case(&name)) {
            return Some(format!("There already is a {} with this name.", word(self.kind)));
        }
        automation::name_trouble(&name).filter(|_| self.fixed.is_none()).map(Into::into)
    }

    fn ready(&self, cx: &App) -> bool {
        let filled = self.kind == Kind::Variable || !self.value.read(cx).value().is_empty();
        filled && !matches!(self.step, Step::Busy) && !self.named(cx).is_empty() && self.wrong(cx).is_none()
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let (account, place, kind, name) = (self.account, self.place.clone(), self.kind, self.named(cx));
        let value = Hidden::new(self.value.read(cx).value().to_string());
        if kind == Kind::Secret {
            // Its text and what could be undone go with the old field.
            self.value = Self::field(String::new(), window, cx);
        }
        let answer = hub(cx).read(cx).engine.save_values(account, place.clone(), kind, vec![(name.clone(), value)]);
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = answer.recv().await.unwrap_or_else(|_| lost([name]));
            let _ = cx.update(|_, cx| renew(account, vec![place.list(kind)], cx));
            let _ = this.update_in(cx, |this, window, cx| {
                if saved.failed.is_empty() {
                    return window.close_dialog(cx);
                }
                this.step = Step::Refused(saved.failed);
                cx.notify();
            });
        })
        .detach();
    }
}

fn lost(names: impl IntoIterator<Item = String>) -> Saved {
    let why = "Oxel stopped before GitHub answered";
    Saved { done: vec![], failed: names.into_iter().map(|name| (name, why.into())).collect() }
}

impl Render for Edit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = matches!(self.step, Step::Busy);
        let name = self.fixed.is_none().then(|| {
            let wrong = self.wrong(cx).map(|why| small_note(why, cx).text_color(color(cx.palette().fg_danger)));
            let field = Input::new(&self.name).aria_label("Name").disabled(busy);
            vstack(6.).child(field_label("Name", true, cx)).child(field).children(wrong)
        });
        let label = if self.kind == Kind::Secret && self.fixed.is_some() { "New value" } else { "Value" };
        let value = Textarea::new(&self.value).aria_label(label).disabled(busy);
        let value = vstack(6.).child(field_label(label, self.kind == Kind::Secret, cx)).child(value);
        let note = match self.kind {
            Kind::Secret => promise(cx),
            Kind::Variable => small_note(
                "Everybody who can read this repository's logs may see it. Passwords belong in a secret.",
                cx,
            ),
        };
        let failed = if let Step::Refused(failed) = &self.step { Some(failures(failed, self.kind, cx)) } else { None };
        let save = Button::new("value-save").primary().label("Save").loading(busy).disabled(!self.ready(cx));
        let save = save.on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        vstack(16.)
            .py(px(8.))
            .children(name)
            .child(value)
            .child(note)
            .children(failed)
            .child(hstack(8.).justify_end().child(cancel(busy)).child(save))
    }
}

/// Many at once, from the text of a `.env` file.
struct Paste {
    account: u64,
    place: Place,
    kind: Kind,
    there: Vec<String>,
    text: Entity<TextareaState>,
    file: EnvFile,
    step: Step,
    done: Vec<String>,
}

fn paste(account: u64, place: Place, kind: Kind, there: Vec<String>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let text = Paste::field(window, cx);
        text.update(cx, |text, cx| text.focus(window, cx));
        Paste { account, place, kind, there, text, file: EnvFile::default(), step: Step::Ask, done: vec![] }
    });
    show(format!("Add {} from a .env file", field(kind)), view, |p| matches!(p.step, Step::Busy), window, cx);
}

impl Paste {
    fn field(window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(5, 10).placeholder("NAME=value"));
        cx.subscribe(&text, |this, text, event: &InputEvent, cx| {
            // A field that was thrown away has nothing more to say.
            if matches!(event, InputEvent::Change) && this.text == text {
                this.file = automation::read_env(&text.read(cx).value());
                cx.notify();
            }
        })
        .detach();
        text
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file.entries.is_empty() || matches!(self.step, Step::Busy) {
            return;
        }
        let (account, place, kind) = (self.account, self.place.clone(), self.kind);
        let values = std::mem::take(&mut self.file).entries;
        let names: Vec<String> = values.iter().map(|(name, _)| name.clone()).collect();
        self.text = Self::field(window, cx);
        let answer = hub(cx).read(cx).engine.save_values(account, place.clone(), kind, values);
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = answer.recv().await.unwrap_or_else(|_| lost(names));
            let _ = cx.update(|_, cx| renew(account, vec![place.list(kind)], cx));
            let _ = this.update_in(cx, |this, window, cx| {
                if saved.failed.is_empty() {
                    return window.close_dialog(cx);
                }
                this.there.extend(saved.done.iter().cloned());
                this.done = saved.done;
                this.step = Step::Refused(saved.failed);
                cx.notify();
            });
        })
        .detach();
    }

    fn table(&self, cx: &App) -> Option<Stateful<Div>> {
        let p = cx.palette();
        let rows = self.file.entries.iter().map(|(name, _)| {
            let known = self.there.iter().any(|there| there.eq_ignore_ascii_case(name));
            let (words, hue) = if known { ("Changes", p.fg_attention) } else { ("New", p.fg_success) };
            hstack(12.)
                .py(px(6.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(div().flex_1().min_w_0().truncate().child(strong(name.clone())))
                .child(small_note("••••••", cx))
                .child(tag(words, hue, p.border_default).flex_none())
        });
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| div().id("env-table").max_h(px(220.)).overflow_y_scroll().children(rows))
    }
}

impl Render for Paste {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = matches!(self.step, Step::Busy);
        let n = self.file.entries.len();
        let skipped = self.file.skipped.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let skipped = (!skipped.is_empty()).then(|| {
            let words = format!("Left out, because they aren't NAME=value with a name GitHub takes: line {skipped}");
            small_note(words, cx).text_color(color(cx.palette().fg_attention))
        });
        let failed = if let Step::Refused(failed) = &self.step {
            let done = (!self.done.is_empty()).then(|| format!("Saved: {}", self.done.join(", ")));
            Some(vstack(8.).child(failures(failed, self.kind, cx)).children(done.map(|done| small_note(done, cx))))
        } else {
            None
        };
        let label = if n == 0 { "Save".to_string() } else { format!("Save {}", counted(n, self.kind)) };
        let save = Button::new("env-save").primary().label(label).loading(busy).disabled(busy || n == 0);
        let save = save.on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        vstack(16.)
            .py(px(8.))
            .child(Textarea::new(&self.text).aria_label("Text of the .env file").disabled(busy))
            .children(self.table(cx))
            .children(skipped)
            .children((self.kind == Kind::Secret).then(|| promise(cx)))
            .children(failed)
            .child(hstack(8.).justify_end().child(cancel(busy)).child(save))
    }
}

/// What to do once a change is through.
pub(super) type Then = Option<Box<dyn FnOnce(&mut App)>>;

/// A question before something is deleted. It stays open until GitHub answered.
struct Really {
    lines: Vec<String>,
    yes: &'static str,
    account: u64,
    change: Change,
    then: Then,
    step: Step,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn ask(
    title: String,
    lines: Vec<String>,
    yes: &'static str,
    account: u64,
    change: Change,
    then: Then,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| Really { lines, yes, account, change, then, step: Step::Ask });
    show(title, view, |really| matches!(really.step, Step::Busy), window, cx);
}

impl Really {
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.step, Step::Busy) {
            return;
        }
        let (account, touches) = (self.account, self.change.touches());
        let answer = hub(cx).read(cx).engine.automate(account, self.change.clone());
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = answer.recv().await.unwrap_or_else(|_| Err("Oxel stopped before GitHub answered".into()));
            let _ = cx.update(|_, cx| renew(account, touches, cx));
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(_) => {
                    window.close_dialog(cx);
                    if let Some(then) = this.then.take() {
                        then(cx);
                    }
                }
                Err(why) => {
                    this.step = Step::Refused(vec![(String::new(), why)]);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for Really {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = matches!(self.step, Step::Busy);
        let lines = self.lines.iter();
        let lines = lines.map(|l| hstack(8.).items_start().child("•").child(div().flex_1().min_w_0().child(l.clone())));
        let why = if let Step::Refused(failed) = &self.step {
            failed.first().map(|(_, why)| trouble(refused::sentence(&refused::why(why)), cx))
        } else {
            None
        };
        let yes = Button::new("really-yes").danger().label(self.yes).loading(busy).disabled(busy);
        let yes = yes.on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        vstack(16.)
            .py(px(8.))
            .child(vstack(6.).children(lines))
            .children(why)
            .child(hstack(8.).justify_end().child(cancel(busy)).child(yes))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn line(name: &str) -> Line {
        Line { name: name.into(), value: None, updated: String::new() }
    }

    #[test]
    fn nobody_uses_it_is_only_said_when_it_is_sure() {
        let list = [line("A"), line("B")];
        let of = |text: Option<&str>| {
            let texts = text.map(|text| vec![("ci.yml".to_string(), text.to_string())]);
            Uses::of(texts, [(Kind::Secret, &list), (Kind::Variable, &[])])
        };
        let uses = of(Some("${{ secrets.A }}"));
        assert_eq!(uses.words(Kind::Secret, "A"), Some(("Used in ci.yml".into(), false)));
        assert_eq!(uses.words(Kind::Secret, "B").map(|(_, nobody)| nobody), Some(true));
        assert_eq!(of(Some("${{ secrets.A }}\nsecrets: inherit")).words(Kind::Secret, "B"), None);
        assert_eq!(of(None).words(Kind::Secret, "B"), None);
    }
}
