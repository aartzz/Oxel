//! What can be done with one codespace: the dialogs, and opening it.
//!
//! Whatever starts a machine asks first, because a running one costs money. That includes opening a
//! stopped one: GitHub starts it by itself then.

use std::{ffi::OsStr, path::PathBuf, time::Duration};

use github::codespaces::{Codespace, Machine};
use gpui_kit::{prelude::*, *};
use sync::{
    GhInfo,
    codespace_work::{Outcome, Work},
    codespaces::SCOPE,
};
use ui::{Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Radio, WindowExt};

use crate::{
    Gap,
    bits::{hstack, strong, vstack},
    hub, leave, outside, refused,
    repos::{field_label, small_note, trouble},
    sign_in::SignInAgain,
    terminal,
};

/// Where all of them are listed on github.com, for looking when nobody knows how it went.
pub(super) const WEB: &str = "https://github.com/codespaces";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Browser,
    VsCode,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Task {
    Start,
    /// Opens a stopped one, which starts it.
    Open(Place),
    Rename,
    Machine,
    Rebuild,
    Export,
    Delete,
}

enum Step {
    Ask,
    Busy,
    Refused(String),
    Unknown,
    /// It worked, and there is something to tell.
    Told(String),
}

struct Act {
    account: u64,
    one: Codespace,
    task: Task,
    name: Option<Entity<InputState>>,
    /// `None` while GitHub hasn't said which there are.
    machines: Option<Vec<Machine>>,
    chosen: Option<String>,
    /// What GitHub said right before deleting, if that was more than the list showed.
    unsaved: Vec<String>,
    step: Step,
}

pub(super) fn close(label: &'static str) -> Button {
    Button::new("codespace-close").label(label).on_click(|_, window, cx| window.close_dialog(cx))
}

/// Asks for the permission, if GitHub is known to refuse without it.
pub(super) fn permission(account: u64, cx: &App) -> Option<Button> {
    if hub(cx).read(cx).engine.has_scope(account, SCOPE) != Some(false) {
        return None;
    }
    let button = Button::new("codespace-permission").primary().label("Sign in again");
    Some(button.on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let ask = SignInAgain { account: Some(account), add: vec![SCOPE.into()], give_up: vec![] };
        window.dispatch_action(Box::new(ask), cx);
    }))
}

pub(super) const PERMISSION: &str =
    "Oxel may not see or change your codespaces yet. GitHub asks you for that permission when you sign in again.";

/// Two or more things as a sentence has them.
pub(super) fn joined(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// `30 minutes`, `4 hours`.
pub(super) fn minutes(count: u32) -> String {
    match count {
        60 => "1 hour".into(),
        n if n > 60 && n % 60 == 0 => format!("{} hours", n / 60),
        n => format!("{n} minutes"),
    }
}

/// The machines to choose from. Each is its own line, and the chosen one is marked.
pub(super) fn machine_list<V: 'static>(
    prefix: &str,
    all: &[Machine],
    chosen: Option<&String>,
    busy: bool,
    pick: fn(&mut V, String),
    cx: &Context<V>,
) -> Div {
    vstack(2.).children(all.iter().map(|machine| {
        let (name, words) = (machine.name.clone(), machine.words());
        let set = {
            let view = cx.weak_entity();
            move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    pick(this, name.clone());
                    cx.notify();
                });
            }
        };
        let also = set.clone();
        let id = SharedString::from(format!("{prefix}-{}", machine.name));
        let radio = Radio::new(id.clone()).accessibility_label(words.clone()).disabled(busy);
        hstack(8.)
            .id(SharedString::from(format!("{id}-row")))
            .py(px(4.))
            .when(!busy, |row| row.cursor_pointer().on_click(move |_, _, cx| also(cx)))
            .child(radio.checked(chosen == Some(&machine.name)).on_change(move |_, _, cx| set(cx)))
            .child(words)
    }))
}

/// What it costs to have a machine on, as GitHub counts it.
pub(super) fn cost(machine: &Machine) -> String {
    format!("Each hour that it's on counts as {} core hours.", machine.cpus)
}

fn stays_on(one: &Codespace) -> String {
    let machine = one.machine.as_ref();
    let what = machine.map_or_else(|| "The machine".into(), |machine| format!("The machine with {}", machine.words()));
    let until = match one.idle_timeout_minutes {
        Some(idle) => format!("stays on until nobody has used it for {}", minutes(idle)),
        None => "stays on until it is stopped or nobody uses it for a while".into(),
    };
    let cost = machine.map(|machine| format!(" {}", cost(machine))).unwrap_or_default();
    format!("{what} {until}.{cost}")
}

/// The path of `gh`, if it acts as this account in a terminal, where Oxel can't choose the login.
fn gh_in_terminal(account: u64, cx: &App) -> Result<PathBuf, String> {
    let hub = hub(cx).read(cx);
    let login = hub.store.accounts().unwrap_or_default().into_iter().find(|a| a.id == account).map(|a| a.login);
    match hub.engine.gh() {
        GhInfo::Off => Err("This needs GitHub's gh command, which is turned off in Oxel's settings.".into()),
        GhInfo::Looking => Err("Oxel is still looking for GitHub's gh command. Try again in a moment.".into()),
        GhInfo::Trouble(why) => Err(format!("This needs GitHub's gh command, but {why}")),
        GhInfo::Found { path, accounts, .. } => {
            let login = login.unwrap_or_default();
            let Some(active) = accounts.iter().find(|a| a.active && a.login.eq_ignore_ascii_case(&login)) else {
                return Err(format!(
                    "In the terminal, gh acts as another account. Run `gh auth switch -u {login}` first."
                ));
            };
            if !active.scopes.iter().any(|scope| scope == SCOPE) {
                return Err("Your gh login lacks the permission for codespaces. Run `gh auth refresh -s codespace`, \
                            then look for gh again in Oxel's settings."
                    .into());
            }
            Ok(path)
        }
    }
}

/// Runs `gh codespace …` in the user's terminal, for what keeps running until its window is closed.
pub(super) fn in_terminal(account: u64, args: &[&str], window: &mut Window, cx: &mut App) {
    let started = gh_in_terminal(account, cx).and_then(|gh| {
        let command: Vec<&OsStr> =
            [gh.as_os_str(), OsStr::new("codespace")].into_iter().chain(args.iter().map(OsStr::new)).collect();
        let home = std::env::home_dir().unwrap_or_else(|| "/".into());
        terminal::run(&home, &command).map_err(|e| format!("The terminal didn't open: {e}."))
    });
    if let Err(why) = started {
        window.open_alert_dialog(cx, move |dialog, _, _| {
            dialog.title("This didn't start in the terminal").description(why.clone())
        });
    }
}

fn open_now(account: u64, one: &Codespace, place: Place, window: &mut Window, cx: &mut App) {
    match place {
        Place::Browser => leave(&one.web_url, Gap::SamePage, cx),
        // The address that `gh codespace code` opens too.
        Place::VsCode => {
            let encoded = sync::code::encode_path(&one.name);
            cx.open_url(&format!("vscode://github.codespaces/connect?name={encoded}&windowId=_blank"));
        }
        Place::Terminal => in_terminal(account, &["ssh", "-c", &one.name], window, cx),
    }
}

/// Opens one that runs, and asks before it opens one that would start.
pub(super) fn open(account: u64, one: Codespace, place: Place, window: &mut Window, cx: &mut App) {
    if one.state.is_running() {
        return open_now(account, &one, place, window, cx);
    }
    ask(account, one, Task::Open(place), window, cx);
}

impl Task {
    fn title(&self) -> &'static str {
        match self {
            Self::Start => "Start this codespace",
            Self::Open(_) => "Start and open this codespace",
            Self::Rename => "Rename this codespace",
            Self::Machine => "Change the machine",
            Self::Rebuild => "Rebuild this codespace",
            Self::Export => "Export changes to a branch",
            Self::Delete => "Delete this codespace",
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Open(_) => "Start and open",
            Self::Rename => "Rename",
            Self::Machine => "Change",
            Self::Rebuild => "Rebuild",
            Self::Export => "Export",
            Self::Delete => "Delete",
        }
    }
}

pub(super) fn ask(account: u64, one: Codespace, task: Task, window: &mut Window, cx: &mut App) {
    let title = task.title();
    let view = cx.new(|cx| Act::new(account, one, task, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = matches!(view.read(cx).step, Step::Busy);
        // Return in a field confirms a dialog, which has to do nothing here.
        let dialog = dialog.on_ok(|_, _, _| false).close_button(!busy).overlay_closable(false).keyboard(!busy);
        dialog.title(title).w(px(540.)).child(view.clone())
    });
}

/// Stops it at once: nothing is lost by that.
pub(super) fn stop(account: u64, one: &Codespace, window: &mut Window, cx: &mut App) {
    let answer = hub(cx).read(cx).engine.work_on_codespace(account, &one.name, Work::Stop);
    window
        .spawn(cx, async move |cx| {
            let why = match answer.recv().await.unwrap_or(Outcome::Unknown) {
                Outcome::Done | Outcome::Unsaved(_) => return,
                Outcome::Refused(why) => refused::sentence(&refused::why(&why)),
                Outcome::Unknown => "No answer came from GitHub. It may still be running, and that costs money. Look \
                                     at its state before you leave."
                    .into(),
            };
            let _ = cx.update(|window, cx| {
                window.open_alert_dialog(cx, move |dialog, _, _| {
                    dialog.title("This codespace wasn't stopped").description(why.clone())
                });
            });
        })
        .detach();
}

impl Act {
    fn new(account: u64, one: Codespace, task: Task, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = (task == Task::Rename).then(|| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(one.title().to_string()));
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input.update(cx, |input, cx| input.focus(window, cx));
            input
        });
        if task == Task::Machine {
            let answer = hub(cx).read(cx).engine.codespace_machines(account, &one.name);
            cx.spawn(async move |this, cx| {
                let answer = answer.recv().await.unwrap_or_else(|_| Err("No answer came from GitHub".into()));
                let _ = this.update(cx, |this, cx| {
                    match answer {
                        Ok(machines) => this.machines = Some(machines),
                        Err(why) => this.step = Step::Refused(why),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        let chosen = one.machine.as_ref().map(|machine| machine.name.clone());
        let unsaved = one.unsaved();
        Self { account, one, task, name, machines: None, chosen, unsaved, step: Step::Ask }
    }

    fn typed(&self, cx: &App) -> String {
        self.name.as_ref().map(|name| name.read(cx).value().trim().to_string()).unwrap_or_default()
    }

    fn choose(&mut self, machine: String) {
        self.chosen = Some(machine);
    }

    fn ready(&self, cx: &App) -> bool {
        matches!(self.step, Step::Ask | Step::Refused(_))
            && match self.task {
                Task::Rename => !self.typed(cx).is_empty() && self.typed(cx) != self.one.title(),
                Task::Machine => {
                    self.machines.is_some() && self.chosen != self.one.machine.as_ref().map(|now| now.name.clone())
                }
                _ => true,
            }
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let work = match &self.task {
            Task::Start => Work::Start,
            Task::Open(place) => {
                let (account, one, place) = (self.account, self.one.clone(), *place);
                self.step = Step::Busy;
                window.close_dialog(cx);
                return window.defer(cx, move |window, cx| open_now(account, &one, place, window, cx));
            }
            Task::Rename => Work::Rename(self.typed(cx)),
            Task::Machine => Work::Machine(self.chosen.clone().unwrap_or_default()),
            Task::Delete => Work::Delete { seen: self.unsaved.clone() },
            Task::Rebuild | Task::Export => return self.wait(window, cx),
        };
        let answer = hub(cx).read(cx).engine.work_on_codespace(self.account, &self.one.name, work);
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // Without an answer nobody knows.
            let outcome = answer.recv().await.unwrap_or(Outcome::Unknown);
            let _ = this.update_in(cx, |this, window, cx| {
                this.step = match outcome {
                    Outcome::Done => return window.close_dialog(cx),
                    Outcome::Refused(why) => Step::Refused(why),
                    Outcome::Unknown => Step::Unknown,
                    Outcome::Unsaved(work) => {
                        this.unsaved = work;
                        Step::Refused("Nothing was deleted: it has unsaved work that wasn't listed here before".into())
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// For what takes minutes and ends with something to tell.
    fn wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let engine = &hub(cx).read(cx).engine;
        let export = (self.task == Task::Export)
            .then(|| engine.export_codespace(self.account, &self.one.name, Duration::from_secs(3)));
        let rebuild = export.is_none().then(|| engine.rebuild_codespace(self.account, &self.one.name));
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let told = match (export, rebuild) {
                (Some(export), _) => export.recv().await.ok().map(|done| {
                    done.map(|export| match export.branch {
                        Some(branch) => format!("The changes are on the branch {branch} now."),
                        None => "The changes are on a branch of their own now.".into(),
                    })
                }),
                (_, Some(rebuild)) => rebuild
                    .recv()
                    .await
                    .ok()
                    .map(|done| done.map(|()| "GitHub is building it anew. That can take a few minutes.".into())),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.step = match told {
                    Some(Ok(text)) => Step::Told(text),
                    Some(Err(why)) => Step::Refused(why),
                    None => Step::Unknown,
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn body(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let body = vstack(12.);
        let about = hstack(4.).flex_wrap().child(strong(self.one.title().to_string())).child("in");
        let about = about.child(strong(self.one.repository.full_name.clone()));
        match self.task {
            Task::Open(_) => {
                body.child(about).child(format!("It's stopped, and opening it starts it. {}", stays_on(&self.one)))
            }
            Task::Start => body.child(about).child(stays_on(&self.one)),
            Task::Rename => {
                let name = self.name.as_ref().map(|name| Input::new(name).aria_label("Name").disabled(busy));
                body.child(vstack(6.).child(field_label("Name", true, cx)).children(name))
            }
            Task::Machine => {
                let body = body.child(about);
                let Some(machines) = &self.machines else {
                    let waits = matches!(self.step, Step::Ask);
                    return body.children(waits.then_some("Asking GitHub which machines there are…"));
                };
                let rows = machine_list("machine", machines, self.chosen.as_ref(), busy, Self::choose, cx);
                let chosen = machines.iter().find(|machine| Some(&machine.name) == self.chosen.as_ref());
                body.child(rows)
                    .children(chosen.map(cost))
                    .child(small_note("A codespace that is on changes at its next start.", cx))
            }
            Task::Rebuild => body
                .child(about)
                .child(
                    "This builds its container anew from the configuration. What isn't in a file of the repository's \
                        folder is lost, such as programs that were installed by hand.",
                )
                .child(stays_on(&self.one)),
            Task::Export => body.child(about).child(format!("It has {}.", joined(&self.unsaved))).child(
                "GitHub commits that and pushes it to a new branch of the repository, or of a fork if you may \
                        not push there. The codespace stays as it is.",
            ),
            Task::Delete if self.unsaved.is_empty() => {
                body.child(about).child("GitHub knows of no unsaved work in it. It can't be brought back.")
            }
            Task::Delete => body
                .child(about)
                .child(trouble(format!("This is lost for good: {}.", joined(&self.unsaved)), cx))
                .child("To keep it, cancel and use \"Export changes to a branch\" first."),
        }
    }
}

impl Render for Act {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = vstack(16.).py(px(8.));
        let buttons = hstack(8.).justify_end();
        if let Step::Told(text) = &self.step {
            return body.child(text.clone()).child(buttons.child(close("Close")));
        }
        if matches!(self.step, Step::Unknown) {
            let words = "No answer came from GitHub, so it isn't known whether this was done. Look at the codespace \
                         on github.com before you try again.";
            let look = outside("codespace-look", "Look on github.com", Gap::SamePage, WEB);
            return body.child(trouble(words, cx)).child(buttons.child(look).child(close("Close")));
        }
        let busy = matches!(self.step, Step::Busy);
        let why = if let Step::Refused(why) = &self.step {
            Some(trouble(refused::sentence(&refused::why(why)), cx))
        } else {
            None
        };
        let waits = (busy && matches!(self.task, Task::Rebuild | Task::Export))
            .then(|| small_note("This can take a few minutes.", cx));
        let verb = match self.task {
            Task::Delete if !self.unsaved.is_empty() => "Delete with this work",
            _ => self.task.verb(),
        };
        let yes = Button::new("codespace-do")
            .label(verb)
            .loading(busy)
            .disabled(!self.ready(cx))
            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        let yes = if self.task == Task::Delete { yes.danger() } else { yes.primary() };
        body.child(self.body(busy, cx))
            .children(why)
            .children(waits)
            .child(buttons.child(close("Cancel").disabled(busy)).child(yes))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{demo, until};

    #[gpui_kit::test]
    fn a_double_click_starts_once(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);
        let one = Codespace { name: "quiet-moon".into(), ..Default::default() };
        let mut act = None;
        // Closing the dialog needs a root that knows of it.
        let window = cx.add_window(|window, cx| {
            let view = act.insert(cx.new(|cx| Act::new(1, one, Task::Start, window, cx))).clone();
            gpui_kit::component::Root::new(view, window, cx)
        });
        let view = act.unwrap();
        let starts = || github.requests().iter().filter(|r| r.method == "POST" && r.path.ends_with("/start")).count();
        cx.run_until_parked();
        assert_eq!(starts(), 0);
        window
            .update(cx, |_, window, cx| {
                view.update(cx, |this, cx| {
                    this.go(window, cx);
                    this.go(window, cx);
                });
            })
            .unwrap();
        until(cx, "the start", |_| starts() > 0);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(starts(), 1);
    }

    #[test]
    fn lists_and_times_read_like_a_sentence() {
        let all = ["a", "b", "c"].map(String::from);
        assert_eq!((joined(&all[..1]), joined(&all)), ("a".into(), "a, b and c".into()));
        assert_eq!([30, 60, 90, 240].map(minutes), ["30 minutes", "1 hour", "90 minutes", "4 hours"]);
    }
}
