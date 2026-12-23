//! Changes waiting to be sent to GitHub.

use rusqlite::params;

use crate::{Change, Result, Store, now};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    Waiting,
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
                    _ => OutboxState::Waiting,
                },
                error: r.get(4)?,
                created_at: r.get::<_, i64>(5)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn queue(&self, account: u64, action: &str) -> Result<i64> {
        let id = {
            let conn = self.writer();
            conn.prepare_cached("INSERT INTO outbox (account, action, created_at) VALUES (?1, ?2, ?3)")?
                .execute(params![account as i64, action, now() as i64])?;
            conn.last_insert_rowid()
        };
        self.announce(Change::Outbox(account));
        Ok(id)
    }

    /// Sent, or thrown away by the user.
    pub fn unqueue(&self, account: u64, id: i64) -> Result<()> {
        self.edit_outbox(account, "DELETE FROM outbox WHERE id = ?1 AND ?2 IS NULL", id, None)
    }

    pub fn fail(&self, account: u64, id: i64, error: &str) -> Result<()> {
        self.edit_outbox(account, "UPDATE outbox SET state = 'failed', error = ?2 WHERE id = ?1", id, Some(error))
    }

    pub fn set_outbox_state(&self, account: u64, id: i64, state: OutboxState) -> Result<()> {
        let sql = match state {
            OutboxState::Waiting => "UPDATE outbox SET state = 'waiting', error = ?2 WHERE id = ?1",
            OutboxState::Sending => "UPDATE outbox SET state = 'sending', error = ?2 WHERE id = ?1",
            OutboxState::Failed => "UPDATE outbox SET state = 'failed', error = ?2 WHERE id = ?1",
        };
        self.edit_outbox(account, sql, id, None)
    }

    fn edit_outbox(&self, account: u64, sql: &str, id: i64, error: Option<&str>) -> Result<()> {
        self.writer().prepare_cached(sql)?.execute(params![id, error])?;
        self.announce(Change::Outbox(account));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::open;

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
}
