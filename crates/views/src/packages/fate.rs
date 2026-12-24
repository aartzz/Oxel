//! Deleting a package or a version, and bringing it back.
//!
//! The dialog says what is lost and wants the package's name typed in. Only a click on its button does it.

use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    package_fate::{KEPT_DAYS, PackageFate, PackageOutcome},
    packages::{self, PackageAt},
};
use ui::{Button, ButtonVariants, Disableable, Input, InputEvent, InputState, WindowExt};

use crate::{
    Gap,
    bits::{hstack, strong, vstack},
    hub, outside, refused,
    repos::trouble,
    sign_in::SignInAgain,
};

enum Step {
    Ask,
    Busy,
    Refused(String),
    Unknown,
}

struct Decide {
    account: u64,
    at: PackageAt,
    fate: PackageFate,
    /// What a version is called on the page. Empty for the whole package.
    version: String,
    /// The package on github.com, for looking when nobody knows how it went.
    url: String,
    typed: Option<Entity<InputState>>,
    step: Step,
}

fn title(fate: &PackageFate) -> &'static str {
    match fate {
        PackageFate::Delete { version: Some(_) } => "Delete this version",
        PackageFate::Delete { version: None } => "Delete this package",
        PackageFate::Restore { version: Some(_) } => "Restore this version",
        PackageFate::Restore { version: None } => "Restore this package",
    }
}

/// A field that redraws the dialog while somebody types.
pub(super) fn field<T: 'static>(hint: &str, window: &mut Window, cx: &mut Context<T>) -> Entity<InputState> {
    let hint = hint.to_string();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
    cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    input.update(cx, |input, cx| input.focus(window, cx));
    input
}

pub(super) fn close(label: &'static str) -> Button {
    Button::new("package-close").label(label).on_click(|_, window, cx| window.close_dialog(cx))
}

pub(super) fn points(all: &[String]) -> Div {
    let point = |text: &String| hstack(8.).items_start().child("•").child(div().flex_1().min_w_0().child(text.clone()));
    vstack(6.).children(all.iter().map(point))
}

/// Asks for the permission, if GitHub is known to refuse without it.
pub(super) fn permission(account: u64, scope: &'static str, what: &str, cx: &App) -> Option<(String, Button)> {
    if hub(cx).read(cx).engine.has_scope(account, scope) != Some(false) {
        return None;
    }
    let words =
        format!("Oxel may not {what} packages yet. GitHub asks you for that permission when you sign in again.");
    let button = Button::new("package-permission").primary().label("Sign in again");
    let button = button.on_click(move |_, window, cx| {
        window.close_dialog(cx);
        let ask = SignInAgain { account: Some(account), add: vec![scope.into()], give_up: vec![] };
        window.dispatch_action(Box::new(ask), cx);
    });
    Some((words, button))
}

pub(super) fn open(
    account: u64,
    at: PackageAt,
    fate: PackageFate,
    version: String,
    url: String,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title(&fate);
    let view = cx.new(|cx| {
        let asks = matches!(fate, PackageFate::Delete { .. });
        let typed = asks.then(|| field(&at.name, window, cx));
        Decide { account, at, fate, version, url, typed, step: Step::Ask }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = matches!(view.read(cx).step, Step::Busy);
        // Return in a field confirms a dialog, which has to do nothing here.
        let dialog = dialog.on_ok(|_, _, _| false).close_button(!busy).overlay_closable(false).keyboard(!busy);
        dialog.title(title).w(px(540.)).child(view.clone())
    });
}

impl Decide {
    fn deletes(&self) -> bool {
        matches!(self.fate, PackageFate::Delete { .. })
    }

    fn ready(&self, cx: &App) -> bool {
        matches!(self.step, Step::Ask | Step::Refused(_))
            && self.typed.as_ref().is_none_or(|typed| typed.read(cx).value().trim() == self.at.name)
    }

    fn costs(&self) -> Vec<String> {
        let days = format!("It can be restored for {KEPT_DAYS} days. After that it's gone for good.");
        match &self.fate {
            PackageFate::Delete { version: Some(_) } => vec![
                format!(
                    "This deletes {} of {}. Whoever asks for exactly this version gets an error.",
                    self.version, self.at.name
                ),
                days,
            ],
            PackageFate::Delete { version: None } => vec![
                format!("{} goes with all its versions. Builds and people that use it get an error.", self.at.name),
                format!("{days} That only works as long as nobody uses the name for a new package."),
            ],
            PackageFate::Restore { version: Some(_) } => {
                vec![format!("After this, {} of {} can be downloaded again.", self.version, self.at.name)]
            }
            PackageFate::Restore { version: None } => {
                vec![format!("{} comes back with the versions it had when it was deleted.", self.at.name)]
            }
        }
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let answer = hub(cx).read(cx).engine.decide_package(self.account, self.at.clone(), self.fate.clone());
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // Without an answer nobody knows.
            let outcome = answer.recv().await.unwrap_or(PackageOutcome::Unknown);
            // What Oxel remembers changed too, which no saved page tells.
            if outcome == PackageOutcome::Done {
                let _ = this.update(cx, |this, cx| {
                    let account = this.account;
                    for want in [packages::package(&this.at), packages::list(&this.at.owner, this.at.kind)] {
                        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(account, want.key())));
                    }
                });
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.step = match outcome {
                    PackageOutcome::Done => return window.close_dialog(cx),
                    PackageOutcome::Refused(why) => Step::Refused(why),
                    PackageOutcome::Unknown => Step::Unknown,
                };
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Decide {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = vstack(16.).py(px(8.));
        let buttons = hstack(8.).justify_end();
        let verb = if self.deletes() { "Delete" } else { "Restore" };
        if matches!(self.step, Step::Unknown) {
            let words = "No answer came from GitHub, so it isn't known whether this was done. Look at the package on \
                         github.com before you try again.";
            let look = outside("package-look", "Look on github.com", Gap::SamePage, self.url.clone());
            return body.child(trouble(words, cx)).child(buttons.child(look).child(close("Close")));
        }
        let body = body.child(points(&self.costs()));
        // Asked for only when it's needed, and before anything is typed.
        if let Some((words, button)) =
            permission(self.account, self.fate.scope(), if self.deletes() { "delete" } else { "restore" }, cx)
        {
            return body.child(words).child(buttons.child(close("Cancel")).child(button));
        }
        let busy = matches!(self.step, Step::Busy);
        let typed = self.typed.as_ref().map(|typed| {
            let words = hstack(4.).flex_wrap().child("Type").child(strong(self.at.name.clone())).child("to confirm");
            vstack(6.).child(words).child(Input::new(typed).aria_label("Name of the package").disabled(busy))
        });
        let why = if let Step::Refused(why) = &self.step {
            Some(trouble(refused::sentence(&refused::why(why)), cx))
        } else {
            None
        };
        let yes = Button::new("package-do")
            .label(verb)
            .loading(busy)
            .disabled(!self.ready(cx))
            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        let yes = if self.deletes() { yes.danger() } else { yes.primary() };
        body.children(typed).children(why).child(buttons.child(close("Cancel").disabled(busy)).child(yes))
    }
}
