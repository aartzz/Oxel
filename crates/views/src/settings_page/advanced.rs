//! The settings file, and what Oxel still leaves to the browser.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, color};

use super::rows::{group, page, settings_file};
use crate::leave;

pub struct Advanced;

impl Render for Advanced {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let help = "Everything you choose in the settings is saved here. You can also edit it by hand.";
        let file = group("Settings file", cx)
            .child(div().text_color(color(cx.palette().fg_muted)).child(help))
            .child(settings_file(cx));
        let left = group("What opens in the browser", cx).child(leave::settings_section(cx.entity_id(), cx));
        page("advanced-settings", [file, left], cx)
    }
}
