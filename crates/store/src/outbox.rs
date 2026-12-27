//! Changes waiting to be sent to GitHub.

use rusqlite::params;
use serde::Serialize;

use crate::{Change, Result, Store, now};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    Waiting,
    /// Written offline. It goes out when the user says so.
    Held,
    /// On its way. Still here after a restart means nobody knows if it arrived.
    Sending,
    /// GitHub refused it. It stays here, with its text, until the user decides.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub id: i64,
    pub account: u64,
    /// JSON. `sync` knows what it means.
    pub action: String,
    pub state: OutboxState,
    pub error: Option<String>,
    pub created_at: u64,
}

impl Store {
    pub fn outbox(&self, account: Option<u64>) -> Result<Vec<OutboxEntry>> {
        let conn = self.reader();
        let mut q = conn.prepare_cached(
            "SELECT id, account, action, state, error, created_at FROM outbox
             WHERE ?1 IS NULL OR account = ?1 ORDER BY id",
        )?;
        let rows = q.query_map([account.map(|a| a as i64)], |r| {
            Ok(OutboxEntry {
                id: r.get(0)?,
                account: r.get::<_, i64>(1)? as u64,
                action: r.get(2)?,
                state: match r.get_ref(3)?.as_str()? {
                    "failed" => OutboxState::Failed,
                    "sending" => OutboxState::Sending,
                    "held" => OutboxState::Held,
                    "waiting" => OutboxState::Waiting,
                    _ => OutboxState::Failed,
                },
                error: r.get(4)?,
                created_at: r.get::<_, i64>(5)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn queue(&self, account: u64, action: &str) -> Result<i64> {
        self.queue_as(account, action, "waiting")
    }

    /// Queues something that waits for the user.
    pub fn queue_held(&self, account: u64, action: &str) -> Result<i64> {
        self.queue_as(account, action, "held")
    }

    fn queue_as(&self, account: u64, action: &str, state: &str) -> Result<i64> {
        let id = {
            let conn = self.writer();
            conn.prepare_cached("INSERT INTO outbox (account, action, created_at, state) VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![account as i64, action, now() as i64, state])?;
            conn.last_insert_rowid()
        };
        self.announce(Change::Outbox(account));
        Ok(id)
    }

    /// Queues several at once and saves what `record` makes of their ids under the setting `key`: all of it or nothing.
    pub fn queue_together<T: Serialize>(
        &self,
        account: u64,
        actions: &[String],
        key: &str,
        record: impl FnOnce(&[i64]) -> T,
    ) -> Result<Vec<i64>> {
        let ids = {
            let mut conn = self.writer();
            let tx = conn.transaction()?;
            let mut ids = vec![];
            for action in actions {
                tx.prepare_cached("INSERT INTO outbox (account, action, created_at) VALUES (?1, ?2, ?3)")?
                    .execute(params![account as i64, action, now() as i64])?;
                ids.push(tx.last_insert_rowid());
            }
            tx.execute(
                "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                params![key, serde_json::to_string(&record(&ids))?],
            )?;
            tx.commit()?;
            ids
        };
        self.announce(Change::Outbox(account));
        Ok(ids)
    }

    /// Sent, or thrown away by the user.
    pub fn unqueue(&self, account: u64, id: i64) -> Result<()> {
        self.edit_outbox(account, "DELETE FROM outbox WHERE id = ?1 AND account = ?3 AND ?2 IS NULL", id, None)
    }

    /// Changes what a waiting or failed entry says, or takes it out with `None`. Not while it is on its way: then
    /// the answer is `false`, as it is if somebody else changed it first.
    pub fn replace_unsent(&self, entry: &OutboxEntry, action: Option<&str>) -> Result<bool> {
        let state = match entry.state {
            OutboxState::Sending => return Ok(false),
            OutboxState::Waiting => "waiting",
            OutboxState::Held => "held",
            OutboxState::Failed => "failed",
        };
        let changed = match action {
            Some(new) => self
                .writer()
                .prepare_cached(
                    "UPDATE outbox SET action = ?6
                     WHERE id = ?1 AND account = ?3 AND action = ?2 AND state = ?4 AND error IS ?5",
                )?
                .execute(params![entry.id, entry.action, entry.account as i64, state, entry.error, new])?,
            None => self
                .writer()
                .prepare_cached(
                    "DELETE FROM outbox
                     WHERE id = ?1 AND account = ?3 AND action = ?2 AND state = ?4 AND error IS ?5",
                )?
                .execute(params![entry.id, entry.action, entry.account as i64, state, entry.error])?,
        };
        self.announce(Change::Outbox(entry.account));
        Ok(changed > 0)
    }

    /// Marks a waiting entry as on its way, unless it says something else by now.
    pub fn claim(&self, entry: &OutboxEntry) -> Result<bool> {
        let sql = "UPDATE outbox SET state = 'sending', error = NULL WHERE id = ?1 AND account = ?3 AND action = ?2 AND state = 'waiting'";
        let claimed =
            self.writer().prepare_cached(sql)?.execute(params![entry.id, entry.action, entry.account as i64])?;
        self.announce(Change::Outbox(entry.account));
        Ok(claimed > 0)
    }

    /// The user lets a held entry go. Not if it says something else by now.
    pub fn release(&self, entry: &OutboxEntry) -> Result<()> {
        let sql =
            "UPDATE outbox SET state = 'waiting' WHERE id = ?1 AND account = ?3 AND action = ?2 AND state = 'held'";
        self.writer().prepare_cached(sql)?.execute(params![entry.id, entry.action, entry.account as i64])?;
        self.announce(Change::Outbox(entry.account));
        Ok(())
    }

    /// A stale Retry button must never reset a request already in flight.
    pub fn retry_failed(&self, entry: &OutboxEntry) -> Result<bool> {
        let changed = self.writer().execute(
            "UPDATE outbox SET state = 'waiting', error = NULL
             WHERE id = ?1 AND account = ?2 AND action = ?3 AND state = 'failed' AND error IS ?4",
            params![entry.id, entry.account as i64, entry.action, entry.error],
        )?;
        if changed > 0 {
            self.announce(Change::Outbox(entry.account));
        }
        Ok(changed > 0)
    }

    pub fn fail(&self, account: u64, id: i64, error: &str) -> Result<()> {
        self.edit_outbox(
            account,
            "UPDATE outbox SET state = 'failed', error = ?2 WHERE id = ?1 AND account = ?3",
            id,
            Some(error),
        )
    }

    pub fn set_outbox_state(&self, account: u64, id: i64, state: OutboxState) -> Result<()> {
        let sql = match state {
            OutboxState::Waiting => "UPDATE outbox SET state = 'waiting', error = ?2 WHERE id = ?1 AND account = ?3",
            OutboxState::Held => "UPDATE outbox SET state = 'held', error = ?2 WHERE id = ?1 AND account = ?3",
            OutboxState::Sending => "UPDATE outbox SET state = 'sending', error = ?2 WHERE id = ?1 AND account = ?3",
            OutboxState::Failed => "UPDATE outbox SET state = 'failed', error = ?2 WHERE id = ?1 AND account = ?3",
        };
        self.edit_outbox(account, sql, id, None)
    }

    fn edit_outbox(&self, account: u64, sql: &str, id: i64, error: Option<&str>) -> Result<()> {
        self.writer().prepare_cached(sql)?.execute(params![id, error, account as i64])?;
        self.announce(Change::Outbox(account));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::open;

    #[test]
    fn competing_windows_claim_once_and_reopening_keeps_the_unsent_draft() {
        let (dir, store) = open();
        let path = dir.path().join("oxel.db");
        let other = Store::open(&path).unwrap();
        let id = store.queue(1, "first").unwrap();
        store.queue_held(1, "review before sending").unwrap();
        let entry = store.outbox(Some(1)).unwrap().remove(0);
        let start = std::sync::Barrier::new(2);
        let claim = |db: &Store| {
            start.wait();
            db.claim(&entry).unwrap()
        };
        std::thread::scope(|scope| {
            let second = scope.spawn(|| claim(&other));
            assert_ne!(claim(&store), second.join().unwrap());
        });
        assert!(!other.replace_unsent(&entry, None).unwrap());
        drop(other);
        drop(store);
        let reopened = Store::open(&path).unwrap();
        let entries = reopened.outbox(Some(1)).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, id);
        assert_eq!(entries[0].state, OutboxState::Sending);
        assert_eq!(entries[1].state, OutboxState::Held);
        assert_eq!(entries[1].action, "review before sending");
        assert!(!reopened.claim(&entry).unwrap());
    }

    #[test]
    fn stale_account_cannot_edit_or_send_another_accounts_work() {
        let (_dir, store) = open();
        let id = store.queue_held(1, "draft").unwrap();
        let original = store.outbox(Some(1)).unwrap();
        let mut wrong = original[0].clone();
        wrong.account = 2;
        store.release(&wrong).unwrap();
        assert_eq!(store.outbox(None).unwrap(), original);
        store.release(&original[0]).unwrap();
        let waiting = store.outbox(None).unwrap();
        assert!(!store.claim(&wrong).unwrap());
        assert!(!store.replace_unsent(&wrong, Some("changed")).unwrap());
        assert!(!store.replace_unsent(&wrong, None).unwrap());
        store.fail(2, id, "refused").unwrap();
        store.set_outbox_state(2, id, OutboxState::Sending).unwrap();
        store.unqueue(2, id).unwrap();
        assert_eq!(store.outbox(None).unwrap(), waiting);
        assert!(store.claim(&waiting[0]).unwrap());
        assert!(!store.claim(&waiting[0]).unwrap());
    }

    #[test]
    fn retry_cannot_reopen_a_request_in_flight_or_send_edited_text() {
        let (_dir, store) = open();
        let id = store.queue(1, "draft").unwrap();
        store.fail(1, id, "offline").unwrap();
        let failed = store.outbox(None).unwrap().remove(0);
        assert!(store.retry_failed(&failed).unwrap());
        assert!(store.claim(&failed).unwrap());
        assert!(!store.retry_failed(&failed).unwrap());
        assert!(!store.claim(&failed).unwrap());
        store.fail(1, id, "offline").unwrap();
        assert!(store.replace_unsent(&failed, Some("edited")).unwrap());
        assert!(!store.retry_failed(&failed).unwrap());
    }

    #[test]
    fn failed_changes_keep_their_text() {
        let (_dir, store) = open();
        let id = store.queue(1, "{\"comment\":\"hello\"}").unwrap();
        store.fail(1, id, "locked").unwrap();
        let entry = store.outbox(Some(1)).unwrap().remove(0);
        assert_eq!((entry.state, entry.error.as_deref()), (OutboxState::Failed, Some("locked")));
        assert!(entry.action.contains("hello"));
        store.set_outbox_state(1, id, OutboxState::Waiting).unwrap();
        assert_eq!(store.outbox(None).unwrap()[0].state, OutboxState::Waiting);
        store.unqueue(1, id).unwrap();
        assert!(store.outbox(None).unwrap().is_empty());
    }

    #[test]
    fn what_is_on_its_way_stays_as_it_is() {
        let (_dir, store) = open();
        store.queue(1, "old").unwrap();
        let read = store.outbox(None).unwrap().remove(0);
        assert!(store.replace_unsent(&read, Some("new")).unwrap());
        // Whoever read the old text neither sends it nor changes it again.
        assert!(!store.claim(&read).unwrap() && !store.replace_unsent(&read, None).unwrap());
        let read = store.outbox(None).unwrap().remove(0);
        assert_eq!((read.action.as_str(), read.state), ("new", OutboxState::Waiting));
        assert!(store.claim(&read).unwrap());
        assert!(!store.replace_unsent(&read, None).unwrap());
        store.fail(1, read.id, "refused").unwrap();
        assert!(!store.replace_unsent(&read, None).unwrap());
        let failed = store.outbox(None).unwrap().remove(0);
        assert!(store.replace_unsent(&failed, None).unwrap());
        assert!(store.outbox(None).unwrap().is_empty());
    }
}
