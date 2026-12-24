//! The place of the tab "Security", which isn't built yet: a way to the same page on github.com.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, color};

use crate::{Gap, Page, Route, bits::vstack, leave::outside};

pub struct SecurityPage {
    route: Route,
    focus: FocusHandle,
}

impl SecurityPage {
    pub fn new(route: Route, cx: &mut Context<Self>) -> Self {
        Self { route, focus: cx.focus_handle() }
    }
}

impl Focusable for SecurityPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SecurityPage {
    fn title(&self, _: &App) -> SharedString {
        self.route.title().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.route.icon(), cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.route.clone())
    }
}

impl Render for SecurityPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let open = outside("open-security", "Open on github.com", Gap::Security, self.route.url());
        let text = div().text_color(color(p.fg_muted)).child("Oxel doesn't show security alerts yet.");
        div()
            .id("security-page")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(p.bg_default))
            .child(vstack(12.).size_full().items_center().justify_center().child(text).child(open))
    }
}
