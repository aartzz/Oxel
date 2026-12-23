//! Ticking a box of a task list or moving it, which changes the text it is in.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Remark;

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

#[derive(Deserialize)]
struct Text {
    body: Option<String>,
}

impl Tick {
    /// Reads the text again first. If somebody changed it meanwhile, theirs stays.
    pub(crate) fn send(&self, client: &Client, at: &str) -> Result<(), ApiError> {
        let same = |a: &str, b: &str| a.replace("\r\n", "\n").trim_end() == b.replace("\r\n", "\n").trim_end();
        let now = client.get::<Text>(at)?.body.unwrap_or_default();
        if same(&now, &self.after) {
            return Ok(());
        }
        if !same(&now, &self.before) {
            return Err(ApiError::Status {
                status: 409,
                message: "somebody changed this text since you saw it, so it stays as it was".into(),
            });
        }
        client.write(Method::PATCH, at, Some(&json!({ "body": self.after }))).map(drop)
    }
}
