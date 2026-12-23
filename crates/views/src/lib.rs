//! One module per GitHub page. Draws from the store, never from the network.

mod actions;
mod bits;
mod code;
mod content;
mod create;
mod editor;
mod hub;
mod inbox;
mod local;
mod page;
mod patch;
mod picker;
mod query;
mod refused;
mod route;
pub mod rules;
mod search;
mod settings_page;
mod sign_in;
mod thread;
pub mod updates;

pub use actions::{ActionsPage, RunPage};
pub use code::{
    BlamePage, BranchesPage, CodePage, CodeSearchPage, CommitPage, CommitsPage, ComparePage, ReleasesPage, TagsPage,
};
pub use create::{NewIssuePage, NewPullPage};
pub use hub::{CloneInfo, ClonesChanged, Hub, Open, SettingsChanged, avatar, hub, open_link};
pub use inbox::InboxView;
pub use local::{ClonesPage, LocalPage};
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
    code::bind_keys(cx);
    actions::bind_keys(cx);
    editor::bind_keys(cx);
    create::bind_keys(cx);
    local::bind_keys(cx);
    picker::bind_keys(cx);
}
