//! What was written offline and waits until the user says that it may go out.

use github::ApiError;
use store::{OutboxEntry, OutboxState};

use crate::{
    Action, Edit, Engine, Health, Inner, commit_talk::CommitTalk, discussions::DiscussionChange, gists::GistChange,
    reviews::PendingChange,
};

/// Which changes made offline wait for the user, once GitHub can be reached again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hold {
    #[default]
    Nothing,
    /// Comments and reviews. The thread may have moved on.
    Words,
    Everything,
}

impl Action {
    /// The comment or review that this sends, as others will read it.
    pub fn words(&self) -> Option<&str> {
        match self {
            Self::Edit {
                edit:
                    Edit::Comment { body }
                    | Edit::Reply { body, .. }
                    | Edit::FileComment { body, .. }
                    | Edit::Review { body, .. }
                    | Edit::Pending(PendingChange::Submit { body, .. }),
                ..
            }
            | Self::Discussion { change: DiscussionChange::Comment { body, .. }, .. }
            | Self::Gist { change: GistChange::Comment { body, .. } }
            | Self::CommitTalk { change: CommitTalk::Add { body, .. }, .. } => Some(body),
            _ => None,
        }
    }

    fn words_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Edit {
                edit:
                    Edit::Comment { body }
                    | Edit::Reply { body, .. }
                    | Edit::FileComment { body, .. }
                    | Edit::Review { body, .. }
                    | Edit::Pending(PendingChange::Submit { body, .. }),
                ..
            }
            | Self::Discussion { change: DiscussionChange::Comment { body, .. }, .. }
            | Self::Gist { change: GistChange::Comment { body, .. } }
            | Self::CommitTalk { change: CommitTalk::Add { body, .. }, .. } => Some(body),
            _ => None,
        }
    }

    fn waits_for_user(&self, hold: Hold) -> bool {
        match hold {
            Hold::Nothing => false,
            Hold::Words => self.words().is_some(),
            // The inbox is the user's own, and nobody else sees what is read. These two ask by themselves.
            Hold::Everything => !matches!(
                self,
                Self::MarkRead { .. }
                    | Self::MarkAllRead { .. }
                    | Self::MarkDone { .. }
                    | Self::Edit { edit: Edit::Fate(_) | Edit::Task { .. }, .. }
            ),
        }
    }
}

impl Engine {
    pub fn hold_offline(&self, hold: Hold) {
        self.inner.state().hold = hold;
    }

    /// Lets a change go that waited for the user.
    pub fn release(&self, entry: &OutboxEntry) -> store::Result<()> {
        if entry.state == OutboxState::Held {
            self.inner.store.release(entry)?;
            self.inner.outbox_changed();
        }
        Ok(())
    }

    /// Another text for a comment or review that isn't on its way yet. `false` if it is by now.
    pub fn rewrite(&self, entry: &OutboxEntry, text: &str) -> store::Result<bool> {
        let Ok(mut action) = serde_json::from_str::<Action>(&entry.action) else { return Ok(false) };
        let Some(words) = action.words_mut() else { return Ok(false) };
        *words = text.into();
        let new = serde_json::to_string(&action)?;
        self.inner.store.replace_unsent(entry, Some(&new))
    }

    /// Throws away a change that GitHub doesn't have, and shows the pages without it. `false` if it is on its way.
    pub fn withdraw(&self, entry: &OutboxEntry) -> store::Result<bool> {
        if entry.state == OutboxState::Failed {
            return self.discard(entry).map(|()| true);
        }
        let (account, inner) = (entry.account, &self.inner);
        let action = serde_json::from_str::<Action>(&entry.action).ok();
        {
            let _still = inner.hold_pages();
            if !inner.store.replace_unsent(entry, None)? {
                return Ok(false);
            }
            if let Some(action) = &action {
                action.undo(account, &inner.store)?;
            }
        }
        for want in action.iter().flat_map(|action| action.touches_in(account, &inner.store)) {
            if inner.store.page(account, &want.key())?.is_some() {
                inner.renew(account, want);
            }
        }
        if entry.action.contains(crate::attachments::SCHEME) {
            self.spawn(|inner| inner.sweep_attachments());
        }
        Ok(true)
    }
}

impl Inner {
    /// Whether `action`, made right now, waits for the user.
    pub(crate) fn holds(&self, account: u64, action: &Action) -> bool {
        let state = self.state();
        let offline = state.accounts.get(&account).is_some_and(|live| live.status.health == Health::Offline);
        offline && action.waits_for_user(state.hold)
    }

    /// The same for one that couldn't be sent because of `error`.
    pub(crate) fn holds_after(&self, action: &Action, error: &ApiError) -> bool {
        Health::from(error) == Health::Offline && action.waits_for_user(self.state().hold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_others_read_waits_for_the_user() {
        let comment = Action::edit("a/b", 1, Edit::Comment { body: "Hi".into() });
        let title = Action::edit("a/b", 1, Edit::Title { title: "Hi".into() });
        let read = Action::MarkRead { thread: "1".into() };
        let waits = |hold| [&comment, &title, &read].map(|action| action.waits_for_user(hold));
        assert_eq!(waits(Hold::Nothing), [false; 3]);
        assert_eq!(waits(Hold::Words), [true, false, false]);
        assert_eq!(waits(Hold::Everything), [true, true, false]);
        assert_eq!(comment.words(), Some("Hi"));
    }
}
