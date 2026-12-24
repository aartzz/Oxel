//! Reading a person's codespaces.

use github::codespaces::Codespace;
use store::Store;

use crate::Want;

/// Asked for when somebody first wants it, and not at every sign-in.
pub const SCOPE: &str = "codespace";

pub fn list() -> Want {
    Want::rest("/user/codespaces?per_page=100")
}

/// The list as it was last read.
pub fn saved(store: &Store, account: u64) -> Option<Vec<Codespace>> {
    crate::automation::saved(store, account, &list(), "codespaces")
}
