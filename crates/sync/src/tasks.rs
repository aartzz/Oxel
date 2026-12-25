//! Ticking a box of a task list or moving it, which changes the text it is in.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Remark, comment_tools::may_replace};

/// One box ticked in a text, its tick taken back, or its item moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tick {
    pub on: Remark,
    /// Which box, counted from the top of the text.
    pub index: usize,
    /// The box whose place it takes. `None` ticks it.
    #[serde(default)]
    pub to: Option<usize>,
    /// The whole text as the user saw it.
    pub before: String,
    /// The whole text with the change.
    pub after: String,
}

impl Tick {
    /// Reads the text again first. If somebody changed it meanwhile, theirs stays.
    pub(crate) fn send(&self, client: &Client, at: &str) -> Result<(), ApiError> {
        if !may_replace(client, at, &self.before, &self.after)? {
            return Ok(());
        }
        client.write(Method::PATCH, at, Some(&json!({ "body": self.after }))).map(drop)
    }
}
