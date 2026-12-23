//! One module per GitHub page. Draws from the store, never from the network.

mod hub;
mod inbox;
mod page;
mod route;
mod sign_in;

pub use hub::{Hub, Open, avatar, hub};
pub use inbox::InboxView;
pub use page::{AnyPage, Page};
pub use route::{Place, Route};
pub use sign_in::{SignInView, SignedIn};

/// The keyboard shortcuts every page brings along.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    inbox::bind_keys(cx);
}
