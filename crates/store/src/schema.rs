//! The database layout. Add a step to change it; never edit one that has shipped.

use rusqlite::{Connection, Transaction};

const STEPS: &[&str] = &[
    // 1: accounts, inbox, pages, outbox
    "
    CREATE TABLE account (
        id INTEGER PRIMARY KEY,
        login TEXT NOT NULL,
        name TEXT,
        avatar_url TEXT NOT NULL DEFAULT '',
        position INTEGER NOT NULL DEFAULT 0
    ) STRICT;

    CREATE TABLE thread (
        account INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        id TEXT NOT NULL,
        repo TEXT NOT NULL,
        kind TEXT NOT NULL,
        number INTEGER,
        title TEXT NOT NULL,
        reason TEXT NOT NULL,
        unread INTEGER NOT NULL,
        updated_at TEXT NOT NULL,
        subject_url TEXT,
        comment_url TEXT,
        private INTEGER NOT NULL DEFAULT 0,
        avatar_url TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (account, id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX thread_by_time ON thread (account, updated_at DESC);

    -- What Oxel knows about a thread that GitHub doesn't.
    CREATE TABLE thread_mark (
        account INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        id TEXT NOT NULL,
        saved INTEGER NOT NULL DEFAULT 0,
        snoozed_until INTEGER,
        archived_at TEXT,
        PRIMARY KEY (account, id)
    ) STRICT, WITHOUT ROWID;

    -- Every issue and pull request seen so far. Feeds inbox icons and search.
    CREATE TABLE item (
        account INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        repo TEXT NOT NULL COLLATE NOCASE,
        number INTEGER NOT NULL,
        is_pr INTEGER NOT NULL,
        title TEXT NOT NULL,
        state TEXT NOT NULL,
        author TEXT NOT NULL DEFAULT '',
        updated_at TEXT NOT NULL,
        -- The newest thread time this was checked for, so one that can't be read isn't asked for forever.
        checked_for TEXT NOT NULL DEFAULT '',
        opened_at INTEGER,
        PRIMARY KEY (account, repo, number)
    ) STRICT, WITHOUT ROWID;

    -- Whole API answers, by request.
    CREATE TABLE page (
        account INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        key TEXT NOT NULL,
        body TEXT NOT NULL,
        etag TEXT,
        next TEXT,
        fetched_at INTEGER NOT NULL,
        used_at INTEGER NOT NULL,
        PRIMARY KEY (account, key)
    ) STRICT, WITHOUT ROWID;

    -- Changes waiting to be sent, oldest first.
    CREATE TABLE outbox (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        account INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
        action TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'waiting',
        error TEXT,
        created_at INTEGER NOT NULL
    ) STRICT;

    CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
    ",
    // 2: what inbox rules and alerts need
    "
    ALTER TABLE item ADD COLUMN labels TEXT NOT NULL DEFAULT '[]';
    -- 'passing', 'failing', 'pending' or nothing.
    ALTER TABLE item ADD COLUMN checks TEXT NOT NULL DEFAULT '';
    UPDATE item SET checked_for = '', updated_at = '';
    -- The reason a thread last sent an alert for.
    ALTER TABLE thread_mark ADD COLUMN alerted TEXT;
    ",
    // 3: threads muted until the user says otherwise
    "ALTER TABLE thread_mark ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;",
];

pub fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let done: usize = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?.max(0) as usize;
    for (i, step) in STEPS.iter().enumerate().skip(done) {
        let tx: Transaction = conn.transaction()?;
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache as a version with only the first `steps` steps left it, with something in every table.
    fn old(steps: usize) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        STEPS[..steps].iter().for_each(|step| conn.execute_batch(step).unwrap());
        conn.pragma_update(None, "user_version", steps as i64).unwrap();
        conn.execute_batch(
            "INSERT INTO account (id, login) VALUES (1, 'mona');
             INSERT INTO thread (account, id, repo, kind, title, reason, unread, updated_at)
                 VALUES (1, 't', 'acme/rocket', 'Issue', 'Fuel', 'mention', 1, '2026-01-01T00:00:00Z');
             INSERT INTO thread_mark (account, id, saved, snoozed_until, archived_at) VALUES (1, 't', 1, 77, '2025');
             INSERT INTO item (account, repo, number, is_pr, title, state, updated_at)
                 VALUES (1, 'acme/rocket', 7, 0, 'Fuel', 'open', '2026-01-01T00:00:00Z');
             INSERT INTO page (account, key, body, fetched_at, used_at) VALUES (1, 'k', '{}', 5, 6);
             INSERT INTO outbox (account, action, created_at) VALUES (1, '{\"a\":1}', 9);
             INSERT INTO setting VALUES ('theme', 'dark');",
        )
        .unwrap();
        conn
    }

    fn check(conn: &Connection) {
        let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(one("PRAGMA user_version"), STEPS.len() as i64);
        assert_eq!(one("SELECT count(*) FROM account WHERE login = 'mona'"), 1);
        assert_eq!(one("SELECT count(*) FROM thread WHERE unread = 1 AND title = 'Fuel'"), 1);
        assert_eq!(
            one("SELECT count(*) FROM thread_mark WHERE saved = 1 AND snoozed_until = 77 AND archived_at = '2025'
                 AND muted = 0"),
            1
        );
        assert_eq!(one("SELECT count(*) FROM item WHERE number = 7 AND labels = '[]'"), 1);
        assert_eq!(one("SELECT count(*) FROM page WHERE body = '{}' AND used_at = 6"), 1);
        assert_eq!(one("SELECT count(*) FROM outbox WHERE state = 'waiting' AND action = '{\"a\":1}'"), 1);
        assert_eq!(one("SELECT count(*) FROM setting WHERE value = 'dark'"), 1);
    }

    #[test]
    fn a_cache_of_an_older_version_keeps_everything() {
        for steps in 1..STEPS.len() {
            let mut conn = old(steps);
            migrate(&mut conn).unwrap();
            check(&conn);
            // Opening it again changes nothing.
            migrate(&mut conn).unwrap();
            check(&conn);
        }
    }

    #[test]
    fn a_step_cut_off_in_the_middle_starts_over() {
        for (steps, next) in STEPS.iter().enumerate().skip(1) {
            let mut conn = old(steps);
            // Oxel ends with the step done but not committed: SQLite takes it all back.
            let tx = conn.transaction().unwrap();
            tx.execute_batch(next).unwrap();
            drop(tx);
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(version, steps as i64);
            migrate(&mut conn).unwrap();
            check(&conn);
        }
    }
}
