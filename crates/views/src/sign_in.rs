//! Signing in with a code, shown when there is no account and from the account menu.

use github::scopes;
use gpui_kit::{prelude::*, *};
use sync::{Permissions, SignIn};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, Spinner, color, emblem, octicon};

use crate::hub;

/// Signs in again, for a permission that wasn't asked for before. Without an account it is for the
/// one in front.
#[derive(Clone, Default, PartialEq, Action)]
#[action(namespace = account, no_json)]
pub struct SignInAgain {
    pub account: Option<u64>,
    /// Besides what every sign-in has.
    pub add: Vec<String>,
    pub give_up: Vec<String>,
}

enum Step {
    Ready,
    Asking,
    Code { code: SharedString, url: SharedString, copied: bool },
    Failed(SharedString),
}

/// The new account is ready.
pub struct SignedIn(pub u64);

pub struct SignInView {
    step: Step,
    ask: Permissions,
    /// Dropping this cancels the sign-in.
    progress: Option<Task<()>>,
}

impl EventEmitter<SignedIn> for SignInView {}

impl SignInView {
    pub fn new(ask: Permissions, _: &mut Context<Self>) -> Self {
        Self { step: Step::Ready, ask, progress: None }
    }

    /// What this sign-in is for.
    fn purpose(&self) -> String {
        let Permissions { account, add, give_up } = &self.ask;
        match (add.is_empty(), give_up.is_empty()) {
            (false, _) => format!("Sign in again, and Oxel can also {}.", scopes::meanings(add)),
            (_, false) => format!("Sign in again, and Oxel can no longer {}.", scopes::meanings(give_up)),
            _ if account.is_some() => "Sign in again to give Oxel the permissions it lacks.".into(),
            _ => "Sign in to see your notifications, pull requests and issues.".into(),
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let events = hub(cx).read(cx).engine.sign_in_for(self.ask.clone());
        self.step = Step::Asking;
        self.progress = Some(cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match event {
                        SignIn::Code { code, url } => {
                            this.step = Step::Code { code: code.into(), url: url.into(), copied: false }
                        }
                        SignIn::Done { account, .. } => {
                            this.step = Step::Ready;
                            cx.activate(true);
                            cx.emit(SignedIn(account));
                        }
                        SignIn::Failed(why) => this.step = Step::Failed(why.into()),
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn copy_and_open(&mut self, cx: &mut Context<Self>) {
        if let Step::Code { code, url, copied } = &mut self.step {
            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
            *copied = true;
            // GitHub's own address, but it did come from the network.
            if url.starts_with("https://github.com/") {
                cx.open_url(url);
            }
            cx.notify();
        }
    }
}

impl Render for SignInView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let small =
            |text: &str| div().text_center().text_size(px(12.)).text_color(color(p.fg_muted)).child(text.to_string());
        let start = |label: &str, cx: &mut Context<Self>| {
            Button::new("sign-in")
                .primary()
                .label(label.to_string())
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        };
        let body = div().flex().flex_col().items_center().gap(px(16.));
        let body = match &self.step {
            Step::Ready => body
                .child(div().text_center().child(self.purpose()))
                .child(start("Sign in with GitHub", cx))
                .child(small("Opens github.com in your browser. Oxel never sees your password.")),
            Step::Asking => {
                body.child(Button::new("sign-in").primary().label("Sign in with GitHub").loading(true).disabled(true))
            }
            Step::Code { code, copied, .. } => body
                .child("Enter this code on GitHub:")
                .child(
                    div()
                        .id("code")
                        .aria_label(format!("Code {code}"))
                        .px(px(24.))
                        .py(px(12.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .bg(color(p.bg_muted))
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(28.))
                        .line_height(px(36.))
                        .child(code.clone()),
                )
                .child(
                    Button::new("open-github")
                        .primary()
                        .label(if *copied { "Copied. Open GitHub again" } else { "Copy code and open GitHub" })
                        .on_click(cx.listener(|this, _, _, cx| this.copy_and_open(cx))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(Spinner::new())
                        .child(small("Waiting for you to approve Oxel on GitHub")),
                ),
            Step::Failed(why) => body
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .text_color(color(p.fg_danger))
                        .child(octicon(Octicon::Alert, p.fg_danger).flex_none().mt(px(2.)))
                        .child(div().max_w(px(320.)).child(format!("Signing in didn't work: {why}."))),
                )
                .child(start("Try again", cx)),
        };
        div().size_full().flex().items_center().justify_center().child(
            div()
                .w(px(420.))
                .p(px(32.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(16.))
                .rounded(px(12.))
                .border_1()
                .border_color(color(p.border_default))
                .child(emblem(72., cx))
                .child(div().text_size(px(24.)).line_height(px(32.)).font_weight(FontWeight::SEMIBOLD).child("Oxel"))
                .child(body)
                .child(small("Not made by or affiliated with GitHub.")),
        )
    }
}
