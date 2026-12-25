//! What a page in a tab has to offer.

use std::rc::Rc;

use gpui_kit::*;
use ui::Octicon;

use crate::{Route, route::Mark};

/// Closes a tab, whatever is in it.
pub type CloseTab = Rc<dyn Fn(&mut Window, &mut App)>;

pub trait Page: Render + Focusable {
    fn title(&self, cx: &App) -> SharedString;
    /// The tab's icon and its color.
    fn icon(&self, cx: &App) -> (Octicon, u32);
    /// Where this is, in the bar above the page.
    fn heading(&self, cx: &App) -> SharedString {
        self.title(cx)
    }
    /// The account, address and shape of a picture to show instead of the icon. Organizations
    /// and repositories have square ones.
    fn picture(&self, _: &App) -> Option<(u64, String, bool)> {
        None
    }
    /// How much is new here. Only the inbox counts something.
    fn count(&self, _: &App) -> usize {
        0
    }
    /// Asks before the tab closes, if something would be lost. Returns whether it asks: then `close`
    /// closes the tab later, or never.
    fn ask_before_closing(&self, _: &mut Window, _: &mut Context<Self>, _close: CloseTab) -> bool
    where
        Self: Sized,
    {
        false
    }
    /// Where the page went since it was opened, if it moves in place.
    fn route(&self) -> Option<Route> {
        None
    }
    /// Goes to another part of the same page, for Back and Forward. False if `route` is none.
    fn go(&mut self, _route: &Route, _: &mut Window, _: &mut Context<Self>) -> bool
    where
        Self: Sized,
    {
        false
    }
    /// Goes to a part of the page that a link points to, once it is there.
    fn point(&mut self, _mark: Mark, _: &mut Window, _: &mut Context<Self>)
    where
        Self: Sized,
    {
    }
}

/// Any page, for a list of tabs.
pub trait AnyPage {
    fn view(&self) -> AnyView;
    fn title(&self, cx: &App) -> SharedString;
    fn icon(&self, cx: &App) -> (Octicon, u32);
    fn heading(&self, cx: &App) -> SharedString;
    fn picture(&self, cx: &App) -> Option<(u64, String, bool)>;
    fn count(&self, cx: &App) -> usize;
    fn route(&self, cx: &App) -> Option<Route>;
    fn go(&self, route: &Route, window: &mut Window, cx: &mut App) -> bool;
    fn point(&self, mark: Mark, window: &mut Window, cx: &mut App);
    fn focus(&self, window: &mut Window, cx: &mut App);
    fn ask_before_closing(&self, window: &mut Window, cx: &mut App, close: CloseTab) -> bool;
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
    fn picture(&self, cx: &App) -> Option<(u64, String, bool)> {
        self.read(cx).picture(cx)
    }
    fn count(&self, cx: &App) -> usize {
        self.read(cx).count(cx)
    }
    fn route(&self, cx: &App) -> Option<Route> {
        self.read(cx).route()
    }
    fn go(&self, route: &Route, window: &mut Window, cx: &mut App) -> bool {
        self.update(cx, |page, cx| page.go(route, window, cx))
    }
    fn point(&self, mark: Mark, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.point(mark, window, cx));
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle(cx).focus(window, cx);
    }
    fn ask_before_closing(&self, window: &mut Window, cx: &mut App, close: CloseTab) -> bool {
        self.update(cx, |page, cx| page.ask_before_closing(window, cx, close))
    }
}
