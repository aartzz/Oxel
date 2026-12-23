//! One module per GitHub page. Draws from the store, never from the network.

mod bits;
mod content;
mod hub;
mod inbox;
mod page;
mod route;
pub mod rules;
mod search;
mod settings_page;
mod sign_in;
mod thread;

pub use hub::{Hub, Open, SettingsChanged, avatar, hub, open_link};
pub use inbox::InboxView;
pub use page::{AnyPage, Page};
pub use route::{MY_ISSUES, MY_PULLS, Place, Route};
pub use search::SearchView;
pub use settings_page::SettingsPage;
pub use sign_in::{SignInView, SignedIn};
pub use thread::{ThreadPage, state_icon};

/// The keyboard shortcuts every page brings along.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    inbox::bind_keys(cx);
    thread::bind_keys(cx);
    search::bind_keys(cx);
}
