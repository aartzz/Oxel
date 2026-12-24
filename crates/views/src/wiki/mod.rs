//! A repository's wiki: pages, revision history, and editing.

mod edit;
mod history;
mod page;

pub use edit::WikiEditPage;
pub use history::WikiHistoryPage;
pub use page::WikiPage;

/// A page that wasn't looked at for this many seconds looks for news.
const FRESH: u64 = 30;
/// Git asks GitHub for news of a wiki at most this often.
const OLD: u64 = 300;
