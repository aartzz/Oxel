//! Creating or editing a wiki page (`Route::WikiEdit`).

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, color};

use crate::{Page, Route, bits::vstack};

pub struct WikiEditPage {
    repo: String,
    page: String,
    focus: FocusHandle,
}

impl WikiEditPage {
    pub fn new(account: u64, repo: String, page: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _ = (account, window);
        Self { repo, page, focus: cx.focus_handle() }
    }
}

impl Focusable for WikiEditPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for WikiEditPage {
    fn route(&self) -> Option<Route> {
        Some(Route::WikiEdit { repo: self.repo.clone(), page: self.page.clone() })
    }

    fn title(&self, _: &App) -> SharedString {
        Route::WikiEdit { repo: self.repo.clone(), page: self.page.clone() }.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        let name = if self.page.is_empty() {
            "New wiki page".to_string()
        } else {
            format!("Edit {}", self.page.replace('-', " "))
        };
        format!("{} · {name}", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Book, cx.palette().fg_muted)
    }
}

impl Render for WikiEditPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let url = Route::WikiEdit { repo: self.repo.clone(), page: self.page.clone() }.url();
        let words = div().text_color(color(p.fg_muted)).child("Oxel can read wikis, but not change them yet.");
        let way_out = crate::outside("write-in-browser", "Write on github.com", crate::Gap::Wiki, url);
        div()
            .id("wiki-edit-page")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(p.bg_default))
            .child(vstack(12.).items_center().py(px(80.)).child(words).child(way_out))
    }
}
