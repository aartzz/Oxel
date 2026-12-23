//! Changes the user makes. They show at once, are sent one at a time, and are undone if
//! GitHub refuses them.

use std::{sync::Arc, time::Duration};

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use store::{OutboxEntry, OutboxState};

use crate::{Engine, Inner};

/// GitHub asks for at least a second between changes.
const PAUSE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    MarkRead { thread: String },
    MarkDone { thread: String },
    Unsubscribe { thread: String },
}

impl Action {
    /// Shows the change before GitHub has heard of it.
    fn apply(&self, account: u64, store: &store::Store) -> store::Result<()> {
        match self {
            Self::MarkRead { thread } => store.set_unread(account, thread, false),
            Self::MarkDone { thread } => store.set_archived(account, thread, true),
            Self::Unsubscribe { .. } => Ok(()),
        }
    }

    fn undo(&self, account: u64, store: &store::Store) -> store::Result<()> {
        match self {
            Self::MarkRead { thread } => store.set_unread(account, thread, true),
            Self::MarkDone { thread } => store.set_archived(account, thread, false),
            Self::Unsubscribe { .. } => Ok(()),
        }
    }

    fn send(&self, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::MarkRead { thread } => client.write(Method::PATCH, &format!("/notifications/threads/{thread}"), None),
            Self::MarkDone { thread } => {
                client.write(Method::DELETE, &format!("/notifications/threads/{thread}"), None)
            }
            Self::Unsubscribe { thread } => client.write(
                Method::PUT,
                &format!("/notifications/threads/{thread}/subscription"),
                Some(&serde_json::json!({ "ignored": true })),
            ),
        }
        .map(drop)
    }
}

impl Engine {
    /// Makes a change: visible now, sent as soon as possible.
    pub fn act(&self, account: u64, action: Action) -> store::Result<()> {
        action.apply(account, &self.inner.store)?;
        self.inner.store.queue(account, &serde_json::to_string(&action)?)?;
        self.inner.outbox_changed();
        Ok(())
    }

    pub fn retry(&self, entry: &OutboxEntry) -> store::Result<()> {
        if let Ok(action) = serde_json::from_str::<Action>(&entry.action) {
            action.apply(entry.account, &self.inner.store)?;
        }
        self.inner.store.retry(entry.account, entry.id)?;
        self.inner.outbox_changed();
        Ok(())
    }

    pub fn discard(&self, entry: &OutboxEntry) -> store::Result<()> {
        self.inner.store.unqueue(entry.account, entry.id)
    }
}

impl Inner {
    /// An answer from before a change was sent would bring the old state back.
    pub(crate) fn reapply_waiting(&self, account: u64) -> store::Result<()> {
        for entry in self.store.outbox(Some(account))?.iter().filter(|e| e.state == OutboxState::Waiting) {
            if let Ok(action) = serde_json::from_str::<Action>(&entry.action) {
                action.apply(account, &self.store)?;
            }
        }
        Ok(())
    }

    pub(crate) fn send_outbox(self: &Arc<Self>) {
        loop {
            // Read before looking, so a change queued in between isn't missed.
            let seen = self.state().outbox_version;
            let entries = self.store.outbox(None).unwrap_or_default();
            let next = entries.into_iter().find(|e| e.state == OutboxState::Waiting);
            let stop = match next {
                Some(entry) => {
                    let pause = self.send_one(&entry);
                    self.wait(Some(pause), |s| s.stop.then_some(())).is_some()
                }
                None => self.wait(None, |s| (s.stop || s.outbox_version != seen).then_some(s.stop)) == Some(true),
            };
            if stop {
                return;
            }
        }
    }

    fn outbox_changed(&self) {
        self.state().outbox_version += 1;
        self.wake.notify_all();
    }

    /// Returns how long to wait before the next one.
    fn send_one(&self, entry: &OutboxEntry) -> Duration {
        let Ok(action) = serde_json::from_str::<Action>(&entry.action) else {
            let _ = self.store.fail(entry.account, entry.id, "this change was saved by a newer version of Oxel");
            return Duration::ZERO;
        };
        let result = match self.client(entry.account) {
            Some(client) => action.send(&client),
            None => Err(ApiError::SignedOut),
        };
        match result {
            // Gone already is as good as done.
            Ok(()) | Err(ApiError::NotFound) => {
                let _ = self.store.unqueue(entry.account, entry.id);
                PAUSE
            }
            Err(ApiError::RateLimited { until }) => Duration::from_secs(until.saturating_sub(store::now()).max(1)),
            Err(e) if e.is_temporary() => Duration::from_secs(10).min(self.config.poll_every),
            Err(e) => {
                let _ = action.undo(entry.account, &self.store);
                let _ = self.store.fail(entry.account, entry.id, &e.to_string());
                PAUSE
            }
        }
    }
}
