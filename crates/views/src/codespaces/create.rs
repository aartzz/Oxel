//! Making a new codespace. The button says which machine is asked for and how long it stays on, and
//! only a click on it sends anything.

use github::codespaces::{Codespace, region};
use gpui_kit::{prelude::*, *};
use sync::codespace_work::{Asked, Choices, Making, NewCodespace, asked};
use ui::{
    Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, PopupMenuItem, WindowExt, time,
};

use super::work::{PERMISSION, WEB, close, cost, machine_list, minutes, permission};
use crate::{
    Gap, Route,
    bits::{hstack, strong, vstack},
    hub, outside, refused,
    repos::{field_label, small_note, trouble},
};

const REGIONS: [&str; 4] = ["EastUs", "WestUs2", "WestEurope", "SouthEastAsia"];
const IDLE: [u32; 4] = [15, 30, 60, 240];

enum Step {
    Choose,
    Busy,
    Refused(String),
    Unknown,
    Made(Box<Codespace>),
}

struct Create {
    account: u64,
    repo: String,
    pull: Option<u64>,
    /// Not for a pull request, whose branch GitHub takes by itself.
    branch: Option<Entity<InputState>>,
    /// The branch that `choices` is about.
    asked_for: Option<String>,
    choices: Option<Result<Choices, String>>,
    machine: Option<String>,
    devcontainer: Option<String>,
    location: Option<String>,
    idle: u32,
    step: Step,
}

/// Opens the dialog. `branch` is where to start from, or empty for the default one.
pub fn new_codespace(account: u64, repo: String, pull: Option<u64>, branch: String, window: &mut Window, cx: &mut App) {
    let title = match pull {
        Some(number) => format!("New codespace for {repo} #{number}"),
        None => format!("New codespace for {repo}"),
    };
    let view = cx.new(|cx| Create::new(account, repo, pull, branch, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = matches!(view.read(cx).step, Step::Busy);
        // Return in a field confirms a dialog, which has to do nothing here.
        let dialog = dialog.on_ok(|_, _, _| false).close_button(!busy).overlay_closable(false).keyboard(!busy);
        dialog.title(title.clone()).w(px(600.)).child(view.clone())
    });
}

/// What was asked for without a clear answer, with a way to say that it isn't there.
pub(super) fn unclear(account: u64, one: &Asked, cx: &App) -> Div {
    let when = time::ago_unix(one.when as i64, time::now());
    let when = if when == "now" { "just now".into() } else { when };
    let words = format!(
        "A codespace for {} was asked for {when}, and no clear answer came. If it was made, it runs and costs money. \
         Oxel won't ask for another one there until you have looked.",
        one.repo
    );
    let id = |what: &str| SharedString::from(format!("{what}-{}", one.repo));
    let gone = one.clone();
    let button = Button::new(id("asked-gone")).label("It isn't there").on_click(move |_, _, cx| {
        let _ = hub(cx).read(cx).engine.forget_asked_codespace(account, &gone);
        // What Oxel remembers changed, which no saved page tells.
        let key = sync::codespaces::list().key();
        hub(cx).clone().update(cx, |_, cx| cx.emit(store::Change::Page(account, key)));
    });
    vstack(8.)
        .child(trouble(words, cx))
        .child(hstack(8.).child(outside(id("asked-look"), "Look on github.com", Gap::SamePage, WEB)).child(button))
}

impl Create {
    fn new(
        account: u64,
        repo: String,
        pull: Option<u64>,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = pull.is_none().then(|| {
            let input = cx
                .new(|cx| InputState::new(window, cx).placeholder("The default branch").default_value(branch.clone()));
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.ask(cx),
                _ => {}
            })
            .detach();
            input
        });
        cx.subscribe(&hub(cx).clone(), |_, _, _: &store::Change, cx| cx.notify()).detach();
        let mut this = Self {
            account,
            repo,
            pull,
            branch: field,
            asked_for: None,
            choices: None,
            machine: None,
            devcontainer: None,
            location: None,
            idle: 30,
            step: Step::Choose,
        };
        if permission(account, cx).is_none() {
            this.load(cx);
        }
        this
    }

    fn typed(&self, cx: &App) -> Option<String> {
        let text = self.branch.as_ref()?.read(cx).value().trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    /// Asks again if the branch is another one now.
    fn ask(&mut self, cx: &mut Context<Self>) {
        if self.typed(cx) != self.asked_for && matches!(self.step, Step::Choose | Step::Refused(_)) {
            self.load(cx);
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let branch = self.typed(cx);
        self.asked_for = branch.clone();
        self.choices = None;
        self.step = Step::Choose;
        cx.notify();
        let answer = hub(cx).read(cx).engine.codespace_choices(self.account, self.repo.clone(), branch.clone());
        cx.spawn(async move |this, cx| {
            let answer = answer.recv().await.unwrap_or_else(|_| Err("No answer came from GitHub".into()));
            let _ = this.update(cx, |this, cx| {
                // An older question may be answered last.
                if this.asked_for != branch {
                    return;
                }
                if let Ok(choices) = &answer {
                    let still = |name: &String| choices.machines.iter().any(|machine| machine.name == *name);
                    if !this.machine.as_ref().is_some_and(still) {
                        // The smallest is the cheapest.
                        this.machine = choices.machines.first().map(|machine| machine.name.clone());
                    }
                    this.devcontainer = choices.defaults.defaults.devcontainer_path.clone();
                }
                this.choices = Some(answer);
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, machine: String) {
        self.machine = Some(machine);
    }

    fn waits(&self, cx: &App) -> Option<Asked> {
        let all = asked(&hub(cx).read(cx).store, self.account);
        all.into_iter().find(|one| one.repo.eq_ignore_ascii_case(&self.repo))
    }

    fn ready(&self, cx: &App) -> bool {
        matches!(self.step, Step::Choose | Step::Refused(_))
            && matches!(self.choices, Some(Ok(_)))
            && self.machine.is_some()
            && self.typed(cx) == self.asked_for
            && self.waits(cx).is_none()
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(machine) = self.machine.clone() else { return };
        let new = NewCodespace {
            repo: self.repo.clone(),
            pull: self.pull,
            branch: self.asked_for.clone(),
            machine,
            devcontainer: self.devcontainer.clone(),
            location: self.location.clone(),
            idle_minutes: self.idle,
        };
        let answer = hub(cx).read(cx).engine.make_codespace(self.account, new);
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // Without an answer nobody knows.
            let made = answer.recv().await.unwrap_or(Making::Unknown);
            let _ = this.update(cx, |this, cx| {
                this.step = match made {
                    Making::Done(one) => Step::Made(one),
                    Making::Refused(why) => Step::Refused(why),
                    Making::Unknown => Step::Unknown,
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// A button that opens a list of choices.
    fn choice<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        now: &T,
        all: Vec<(T, String)>,
        set: fn(&mut Self, T),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<T> {
        let view = cx.weak_entity();
        let label = all.iter().find(|(value, _)| value == now).map(|(_, words)| words.clone()).unwrap_or_default();
        let now = now.clone();
        Button::new(id).label(label).dropdown_caret(true).disabled(matches!(self.step, Step::Busy)).dropdown_menu(
            move |mut menu, _, _| {
                for (value, words) in all.clone() {
                    let view = view.clone();
                    let item = PopupMenuItem::new(words).checked(value == now);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let value = value.clone();
                        let _ = view.update(cx, |this, cx| {
                            set(this, value);
                            cx.notify();
                        });
                    }));
                }
                menu
            },
        )
    }

    fn fields(&self, choices: &Choices, cx: &mut Context<Self>) -> Div {
        let busy = matches!(self.step, Step::Busy);
        let machines = machine_list("new-machine", &choices.machines, self.machine.as_ref(), busy, Self::choose, cx);
        let machine = vstack(6.).child(field_label("Machine", true, cx)).child(machines);
        let mut regions = vec![(None, "The nearest".to_string())];
        regions.extend(REGIONS.map(|name| (Some(name.to_string()), region(name).to_string())));
        let region = self.choice("new-region", &self.location, regions, |this, to| this.location = to, cx);
        let idle = IDLE.map(|count| (count, format!("After {} without use", minutes(count)))).to_vec();
        let idle = self.choice("new-idle", &self.idle, idle, |this, to| this.idle = to, cx);
        let one =
            |label, choice: AnyElement| vstack(6.).items_start().child(field_label(label, false, cx)).child(choice);
        // A path that GitHub names as the default is one of the list, or there is none at all.
        let container = (!choices.devcontainers.is_empty()).then(|| {
            let mut all: Vec<_> = choices
                .devcontainers
                .iter()
                .map(|one| {
                    let name = one.display_name.as_ref().or(one.name.as_ref()).filter(|name| !name.is_empty());
                    (Some(one.path.clone()), name.map_or(one.path.clone(), |name| format!("{name} ({})", one.path)))
                })
                .collect();
            if !all.iter().any(|(path, _)| *path == self.devcontainer) {
                all.insert(0, (self.devcontainer.clone(), "GitHub's default".into()));
            }
            let choice = self.choice("new-container", &self.devcontainer, all, |this, to| this.devcontainer = to, cx);
            one("Dev container", choice.into_any_element())
        });
        vstack(16.).child(machine).child(
            hstack(24.)
                .items_start()
                .flex_wrap()
                .child(one("Stops by itself", idle.into_any_element()))
                .child(one("Region", region.into_any_element()))
                .children(container),
        )
    }

    /// What the click means, with the machine and how long it stays on.
    fn promise(&self, choices: &Choices, cx: &App) -> Option<Div> {
        let machine = choices.machines.iter().find(|machine| Some(&machine.name) == self.machine.as_ref())?;
        let payer = choices.defaults.billable_owner.as_ref().map(|owner| owner.login.clone());
        let words = format!(
            "It starts at once and stays on until nobody has used it for {}. {}",
            minutes(self.idle),
            cost(machine)
        );
        let payer =
            payer.filter(|login| !login.is_empty()).map(|login| small_note(format!("{login} pays for it."), cx));
        Some(vstack(4.).child(words).children(payer))
    }
}

impl Render for Create {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = vstack(16.).py(px(8.));
        let buttons = hstack(8.).justify_end();
        if let Some(button) = permission(self.account, cx) {
            return body.child(PERMISSION).child(buttons.child(close("Cancel")).child(button));
        }
        if let Step::Made(one) = &self.step {
            let account = self.account;
            let words = hstack(4.).flex_wrap().child(strong(one.title().to_string())).child("is being set up.");
            let list = Button::new("new-list").primary().label("Your codespaces").on_click(move |_, window, cx| {
                window.close_dialog(cx);
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, Route::Codespaces, false, cx));
            });
            return body
                .child(words)
                .child("Your codespaces show when it's ready to open.")
                .child(buttons.child(close("Close")).child(list));
        }
        let waits = self.waits(cx).filter(|_| !matches!(self.step, Step::Busy));
        if let Some(waits) = waits {
            return body.child(unclear(self.account, &waits, cx)).child(buttons.child(close("Close")));
        }
        if matches!(self.step, Step::Unknown) {
            // It showed up meanwhile, or the person said that it isn't there.
            return body
                .child("Look at your codespaces before you make another one.")
                .child(buttons.child(close("Close")));
        }
        let busy = matches!(self.step, Step::Busy);
        let branch = self.branch.as_ref().map(|branch| {
            let field = Input::new(branch).aria_label("Branch").disabled(busy);
            vstack(6.).child(field_label("Branch", false, cx)).child(field)
        });
        let body = body.children(branch);
        let body = match &self.choices {
            None => body.child("Asking GitHub which machines there are…"),
            Some(Err(why)) => body.child(trouble(refused::sentence(&refused::why(why)), cx)),
            Some(Ok(choices)) if choices.machines.is_empty() => {
                body.child(trouble("GitHub offers no machine for this repository.", cx))
            }
            Some(Ok(choices)) => {
                let choices = choices.clone();
                body.child(self.fields(&choices, cx)).children(self.promise(&choices, cx))
            }
        };
        let why = if let Step::Refused(why) = &self.step {
            Some(trouble(refused::sentence(&refused::why(why)), cx))
        } else {
            None
        };
        let cores = self.choices.as_ref().and_then(|choices| {
            let machine = choices.as_ref().ok()?.machines.iter().find(|m| Some(&m.name) == self.machine.as_ref())?;
            Some(format!("Create and start with {} cores", machine.cpus))
        });
        let yes = Button::new("new-do")
            .primary()
            .label(cores.unwrap_or_else(|| "Create and start".into()))
            .loading(busy)
            .disabled(!self.ready(cx))
            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        body.children(why).child(buttons.child(close("Cancel").disabled(busy)).child(yes))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{demo, until};

    fn posts(github: &testkit::FakeGitHub) -> usize {
        let is = |path: &str| path == "/repos/acme/rocket/codespaces";
        github.requests().iter().filter(|r| r.method == "POST" && is(&r.path)).count()
    }

    fn opened(cx: &mut TestAppContext) -> WindowHandle<Create> {
        let view = cx.add_window(|window, cx| Create::new(1, "acme/rocket".into(), None, "main".into(), window, cx));
        until(cx, "the machines", |cx| view.update(cx, |this, _, cx| this.ready(cx)).unwrap());
        view
    }

    #[gpui_kit::test]
    fn a_double_click_makes_one(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);
        let view = opened(cx);
        view.update(cx, |this, window, cx| {
            this.go(window, cx);
            assert!(!this.ready(cx));
            this.go(window, cx);
        })
        .unwrap();
        until(cx, "the codespace", |cx| view.update(cx, |this, _, _| matches!(this.step, Step::Made(_))).unwrap());
        // A click that comes after the answer.
        view.update(cx, |this, window, cx| this.go(window, cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(posts(&github), 1);
    }

    #[gpui_kit::test]
    fn cancel_makes_none(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);
        let view = opened(cx);
        view.update(cx, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(posts(&github), 0);
        assert!(cx.update(|cx| asked(&hub(cx).read(cx).store, 1).is_empty()));
    }
}
