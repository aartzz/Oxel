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
