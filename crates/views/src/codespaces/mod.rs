//! Codespaces: the page with all of them, and what can be done with one.

mod create;
mod list;
mod menu;
mod ports;
mod secrets;
mod work;

pub use create::new_codespace;
pub use list::CodespacesPage;

use crate::{
    bits::{heading, vstack},
    sign_in::SignInAgain,
};
use gpui_kit::{prelude::*, *};
use sync::codespaces::SCOPE;
use ui::{ActiveLook, Button, ButtonVariants, color};

fn permission(account: u64, cx: &App) -> Div {
    vstack(12.)
        .items_center()
        .p(px(24.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(cx.palette().border_default))
        .child(heading("Permission to see your codespaces"))
        .child("Sign in again and allow Oxel to access your codespaces on GitHub.")
        .child(Button::new("codespaces-sign-in").primary().label("Sign in again").on_click(move |_, window, cx| {
            window.dispatch_action(
                Box::new(SignInAgain { account: Some(account), add: vec![SCOPE.into()], ..Default::default() }),
                cx,
            )
        }))
}
