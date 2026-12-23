//! What a page in a tab has to offer.

use gpui_kit::*;
use ui::Octicon;

pub trait Page: Render + Focusable {
    fn title(&self, cx: &App) -> SharedString;
    /// The tab's icon and its color.
    fn icon(&self, cx: &App) -> (Octicon, u32);
    /// Where this is, in the bar above the page.
    fn heading(&self, cx: &App) -> SharedString {
        self.title(cx)
    }
}

/// Any page, for a list of tabs.
pub trait AnyPage {
    fn view(&self) -> AnyView;
    fn title(&self, cx: &App) -> SharedString;
    fn icon(&self, cx: &App) -> (Octicon, u32);
    fn heading(&self, cx: &App) -> SharedString;
    fn focus(&self, window: &mut Window, cx: &mut App);
}

impl<V: Page> AnyPage for Entity<V> {
    fn view(&self) -> AnyView {
        self.clone().into()
    }
    fn title(&self, cx: &App) -> SharedString {
        self.read(cx).title(cx)
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        self.read(cx).icon(cx)
    }
    fn heading(&self, cx: &App) -> SharedString {
        self.read(cx).heading(cx)
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle(cx).focus(window, cx);
    }
}
