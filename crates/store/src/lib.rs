//! SQLite cache with change notices.
//!
//! Views read from here and nowhere else. Sync writes here, and every write tells the
//! views what changed.

mod inbox;
mod outbox;
mod pins;
mod schema;
mod storage;
pub use storage::Usage;
mod words;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use github::models::User;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};

pub use inbox::{Check, InboxPage, Item, ItemState, Thread};
pub use outbox::{OutboxEntry, OutboxState};
pub use pins::Pin;
pub use words::LocalHit;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("Unsupported cache version {0}. Open it with a newer Oxel.")]
    UnsupportedVersion(i64),
    #[error("the local cache failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("the local cache holds something unreadable: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("could not open the cache folder: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// What a write touched.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Change {
    Accounts,
    Inbox(u64),
    /// Issue and pull request states or titles.
    Items(u64),
    Page(u64, String),
    Outbox(u64),
    /// An image arrived. Holds its URL.
    Image(String),
    /// Online, offline, syncing. Nothing in the database changed.
    Status(u64),
    /// What is kept for reading offline, or how far that is.
    Pins,
    /// A file of a release got further. Nothing in the database changed.
    Transfers,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: String,
}

/// A saved API answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPage {
    pub body: String,
    pub etag: Option<String>,
    pub next: Option<String>,
    pub fetched_at: u64,
}

/// A saved API answer together with its store key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyedPage {
    pub key: String,
    pub page: SavedPage,
}

pub struct Store {
    write: Mutex<Connection>,
    /// Views read through this one, so a long write never makes them wait.
    read: Mutex<Connection>,
    // A broad full-text search must never hold up a view reading a page.
    search: Mutex<Connection>,
    listeners: Mutex<Vec<async_channel::Sender<Change>>>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            private(dir, 0o700)?;
        }
        let mut write = connect(path)?;
        private(path, 0o600)?;
        schema::migrate(&mut write)?;
        let read = connect(path)?;
        read.pragma_update(None, "query_only", true)?;
        let search = connect(path)?;
        search.pragma_update(None, "query_only", true)?;
        Ok(Self {
            search: Mutex::new(search),
            write: Mutex::new(write),
            read: Mutex::new(read),
            listeners: Mutex::default(),
        })
    }

    fn writer(&self) -> MutexGuard<'_, Connection> {
        self.write.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn reader(&self) -> MutexGuard<'_, Connection> {
        self.read.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every change from now on, in order.
    pub fn changes(&self) -> async_channel::Receiver<Change> {
        let (tx, rx) = async_channel::unbounded();
        self.listeners.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
        rx
    }

    pub fn announce(&self, change: Change) {
        self.listeners.lock().unwrap_or_else(|e| e.into_inner()).retain(|tx| tx.try_send(change.clone()).is_ok());
    }

    // Accounts

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let conn = self.reader();
        let mut q = conn.prepare_cached("SELECT id, login, name, avatar_url FROM account ORDER BY position, id")?;
        let rows = q.query_map([], |r| {
            Ok(Account { id: r.get::<_, i64>(0)? as u64, login: r.get(1)?, name: r.get(2)?, avatar_url: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_account(&self, user: &User) -> Result<()> {
        self.writer().execute(
            "INSERT INTO account (id, login, name, avatar_url, position)
             VALUES (?1, ?2, ?3, ?4, (SELECT coalesce(max(position), 0) + 1 FROM account))
             ON CONFLICT (id) DO UPDATE SET login = ?2, name = ?3, avatar_url = ?4",
            params![user.id as i64, user.login, user.name, user.avatar_url],
        )?;
        self.announce(Change::Accounts);
        Ok(())
    }

    /// Deletes the account and everything cached for it. Drafts stay, and what Oxel must remember to not
    /// send something twice.
    pub fn remove_account(&self, account: u64) -> Result<()> {
        {
            let mut conn = self.writer();
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM account WHERE id = ?1", [account as i64])?;
            for of in CACHED_FOR_ACCOUNT {
                tx.execute("DELETE FROM setting WHERE key = ?1", [format!("{of}{account}")])?;
            }
            // These have more behind the account: a search, a workflow, an invitation.
            for of in ["search_look:", "started:", "merge_method:", "invitation:"] {
                let of = format!("{of}{account}:");
                tx.execute("DELETE FROM setting WHERE substr(key, 1, length(?1)) = ?1", [of])?;
            }
            for key in PLACES {
                let text: Option<String> =
                    tx.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0)).optional()?;
                let Some(text) = text else { continue };
                match serde_json::from_str(&text) {
                    Ok(mut value) => {
                        keep_places(&mut value, |of| of != account);
                        tx.execute("UPDATE setting SET value = ?2 WHERE key = ?1", params![key, value.to_string()])?;
                    }
                    // Nobody can read it, so nobody can say whose it is.
                    Err(_) => drop(tx.execute("DELETE FROM setting WHERE key = ?1", [key])?),
                }
            }
            tx.commit()?;
            // Hold reader/search locks so no open read snapshot blocks WAL truncation.
            let _read = self.reader();
            let _search = self.search.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // The rows are gone, but their content stays in free pages until this.
            conn.execute_batch(COMPACT)?;
        }
        self.announce(Change::Accounts);
        Ok(())
    }

    // Saved API answers

    pub fn page(&self, account: u64, key: &str) -> Result<Option<SavedPage>> {
        let conn = self.reader();
        let mut q =
            conn.prepare_cached("SELECT body, etag, next, fetched_at FROM page WHERE account = ?1 AND key = ?2")?;
        Ok(q.query_row(params![account as i64, key], |r| {
            Ok(SavedPage { body: r.get(0)?, etag: r.get(1)?, next: r.get(2)?, fetched_at: r.get::<_, i64>(3)? as u64 })
        })
        .optional()?)
    }

    /// When GitHub last said what is on a page.
    pub fn page_time(&self, account: u64, key: &str) -> Result<Option<u64>> {
        let conn = self.reader();
        let mut q = conn.prepare_cached("SELECT fetched_at FROM page WHERE account = ?1 AND key = ?2")?;
        Ok(q.query_row(params![account as i64, key], |r| r.get::<_, i64>(0)).optional()?.map(|at| at as u64))
    }

    /// Every saved page of `account` whose key starts with `prefix`. Uses a range query so
    /// `_` and `%` in names are matched literally.
    pub fn pages_under(&self, account: u64, prefix: &str) -> Result<Vec<KeyedPage>> {
        let conn = self.reader();
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok(KeyedPage {
                key: r.get(0)?,
                page: SavedPage {
                    body: r.get(1)?,
                    etag: r.get(2)?,
                    next: r.get(3)?,
                    fetched_at: r.get::<_, i64>(4)? as u64,
                },
            })
        };
        if let Some(upper) = next_prefix(prefix) {
            let mut q = conn.prepare_cached(
                "SELECT key, body, etag, next, fetched_at FROM page \
                 WHERE account = ?1 AND key >= ?2 AND key < ?3 ORDER BY key",
            )?;
            let rows = q.query_map(params![account as i64, prefix, upper], map_row)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        } else {
            let mut q = conn.prepare_cached(
                "SELECT key, body, etag, next, fetched_at FROM page \
                 WHERE account = ?1 AND key >= ?2 ORDER BY key",
            )?;
            let rows = q.query_map(params![account as i64, prefix], map_row)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        }
    }

    /// A list that GitHub split into pages, put back together. `None` until the first page is here.
    pub fn list<T: DeserializeOwned>(&self, account: u64, key: &str) -> Result<Option<Vec<T>>> {
        Ok(self.list_so_far(account, key)?.map(|(all, _)| all))
    }

    /// As `list`, and whether all its pages are here.
    pub fn list_so_far<T: DeserializeOwned>(&self, account: u64, key: &str) -> Result<Option<(Vec<T>, bool)>> {
        let Some(mut page) = self.page(account, key)? else { return Ok(None) };
        let mut all: Vec<T> = serde_json::from_str(&page.body)?;
        for n in 2.. {
            if page.next.is_none() {
                break;
            }
            // Later pages may still be loading. Show what is here.
            let Some(more) = self.page(account, &format!("{key}#{n}"))? else { return Ok(Some((all, false))) };
            all.extend(serde_json::from_str::<Vec<T>>(&more.body)?);
            page = more;
        }
        Ok(Some((all, true)))
    }

    /// Drops answers that weren't refreshed for a long time. They can be fetched again.
    pub fn forget_old_pages(&self, days: u64) -> Result<usize> {
        let before = now().saturating_sub(days.saturating_mul(86_400));
        // As with manual clearing, keep the context needed to review or undo queued edits.
        let sql = format!(
            "DELETE FROM page WHERE fetched_at < ?1 AND used_at < ?1 AND key NOT LIKE 'inbox#%'
             AND NOT EXISTS (SELECT 1 FROM outbox WHERE account=page.account)
             AND NOT EXISTS (SELECT 1 FROM pinned AS pin WHERE pin.account=page.account AND {})",
            pins::ABOUT_PIN
        );
        Ok(self.writer().execute(&sql, [before as i64])?)
    }

    pub fn page_as<T: DeserializeOwned>(&self, account: u64, key: &str) -> Result<Option<T>> {
        self.page(account, key)?.map(|p| Ok(serde_json::from_str(&p.body)?)).transpose()
    }

    pub fn save_page(&self, account: u64, key: &str, body: &str, etag: Option<&str>, next: Option<&str>) -> Result<()> {
        let changed = {
            let mut writer = self.writer();
            let conn = writer.transaction()?;
            let old: Option<String> = conn
                .prepare_cached("SELECT body FROM page WHERE account = ?1 AND key = ?2")?
                .query_row(params![account as i64, key], |r| r.get(0))
                .optional()?;
            conn.prepare_cached(
                "INSERT INTO page (account, key, body, etag, next, fetched_at, used_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
                 ON CONFLICT (account, key) DO UPDATE SET body = ?3, etag = ?4, next = ?5, fetched_at = ?6",
            )?
            .execute(params![account as i64, key, body, etag, next, now() as i64])?;
            let changed = old.as_deref() != Some(body);
            if changed {
                words::replace(&conn, account as i64, key, body)?;
            }
            conn.commit()?;
            changed
        };
        if changed {
            let root = key.split_once('#').map_or(key, |(root, _)| root);
            self.announce(Change::Page(account, root.to_string()));
        }
        Ok(())
    }

    /// Keeps the account's saved answers, but asks for each again the next time it's needed.
    pub fn expire_pages(&self, account: u64) -> Result<usize> {
        let sql = "UPDATE page SET fetched_at = 0 WHERE account = ?1 AND key NOT LIKE 'inbox#%'";
        Ok(self.writer().execute(sql, [account as i64])?)
    }

    /// A repository has another name: what is saved about it, and drafts for it, follow. The answers
    /// are asked for again when they are needed, because the old name is still inside them.
    pub fn rename_repo(&self, old: &str, new: &str) -> Result<()> {
        let renamed = |key: &str, before: &str, ends: &[char]| -> Option<String> {
            let marked = format!("{before}{old}");
            let at = key.find(&marked)? + marked.len();
            let whole = key[at..].is_empty() || key[at..].starts_with(ends);
            whole.then(|| format!("{}{before}{new}{}", &key[..at - marked.len()], &key[at..]))
        };
        let accounts: Vec<u64> = self.accounts()?.iter().map(|a| a.id).collect();
        {
            let mut conn = self.writer();
            let tx = conn.transaction()?;
            let keys = |sql: &str| -> Result<Vec<String>> {
                let mut q = tx.prepare(sql)?;
                let rows = q.query_map([old], |r| r.get(0))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            };
            for key in keys("SELECT DISTINCT key FROM page WHERE instr(key, '/repos/' || ?1)")? {
                if let Some(to) = renamed(&key, "/repos/", &['/', '?', '#']) {
                    let sql = "UPDATE OR REPLACE page SET key = ?2, etag = NULL, fetched_at = 0 WHERE key = ?1";
                    tx.execute(sql, [&key, &to])?;
                }
            }
            // What the user wrote is never dropped for a draft that is there already.
            for key in keys("SELECT key FROM setting WHERE instr(key, ':' || ?1)")? {
                if let Some(to) = renamed(&key, ":", &[':', '#']) {
                    tx.execute("UPDATE OR IGNORE setting SET key = ?2 WHERE key = ?1", [&key, &to])?;
                }
            }
            tx.execute("UPDATE words SET repo = ?2 WHERE repo = ?1 COLLATE NOCASE", [old, new])?;
            for table in ["item", "thread", "pinned"] {
                tx.execute(&format!("UPDATE OR IGNORE {table} SET repo = ?2 WHERE repo = ?1"), [old, new])?;
            }
            tx.commit()?;
        }
        for account in accounts {
            self.announce(Change::Inbox(account));
            self.announce(Change::Items(account));
        }
        Ok(())
    }

    /// Drops the saved answers about a repository that is gone. Drafts stay.
    pub fn forget_repo(&self, repo: &str) -> Result<()> {
        {
            let mut conn = self.writer();
            let tx = conn.transaction()?;
            let at = format!("/repos/{repo}");
            let sql = "DELETE FROM page WHERE lower(key) = lower(?1)
                       OR instr(lower(key), lower(?1) || '/')
                       OR instr(lower(key), lower(?1) || '?')
                       OR instr(lower(key), lower(?2))
                       OR instr(lower(key), lower(?3))
                       OR instr(lower(key), lower(?4))";
            tx.execute(
                sql,
                params![at, format!("wiki:{repo}:"), format!("markdown:{repo}:"), format!("merge-async:{repo}:")],
            )?;
            if let Some((owner, name)) = repo.split_once('/') {
                let owner_var = format!("\"owner\":\"{owner}\"");
                let name_var = format!("\"name\":\"{name}\"");
                let repo_var = format!("\"repo\":\"{name}\"");
                tx.execute(
                    "DELETE FROM page WHERE key LIKE 'graphql:%'
                     AND instr(lower(key), lower(?1)) > 0
                     AND (instr(lower(key), lower(?2)) > 0 OR instr(lower(key), lower(?3)) > 0)",
                    params![owner_var, name_var, repo_var],
                )?;
            }
            for table in ["item", "thread", "pinned"] {
                tx.execute(&format!("DELETE FROM {table} WHERE lower(repo) = lower(?1)"), [repo])?;
            }
            tx.commit()?;
        }
        for account in self.accounts()? {
            self.announce(Change::Items(account.id));
            self.announce(Change::Inbox(account.id));
        }
        self.announce(Change::Pins);
        Ok(())
    }

    /// Removes stale paginated tail pages (`key#N` for `N > after_page`) when a list shrinks.
    pub fn forget_pages_after(&self, account: u64, key: &str, after_page: usize) -> Result<()> {
        let prefix = format!("{key}#");
        let conn = self.writer();
        let mut q = conn.prepare_cached(
            "SELECT key FROM page WHERE account = ?1 AND substr(key, 1, length(?2)) = ?2",
        )?;
        let stale: Vec<String> = q
            .query_map(params![account as i64, &prefix], |r| r.get::<_, String>(0))?
            .flatten()
            .filter(|k| k.strip_prefix(&prefix).and_then(|n| n.parse::<usize>().ok()).is_some_and(|n| n > after_page))
            .collect();
        drop(q);
        for k in stale {
            conn.prepare_cached("DELETE FROM page WHERE account = ?1 AND key = ?2")?
                .execute(params![account as i64, k])?;
        }
        Ok(())
    }

    /// Drops the saved answers about an issue that is gone, and `others` by their whole key.
    pub fn forget_issue(&self, repo: &str, number: u64, others: &[String]) -> Result<()> {
        {
            let conn = self.writer();
            let at = format!("/repos/{repo}/issues/{number}");
            let sql = "DELETE FROM page WHERE key = ?1 OR instr(key, ?1 || '/') OR instr(key, ?1 || '?')";
            conn.execute(sql, [at])?;
            for key in others {
                conn.execute("DELETE FROM page WHERE key = ?1", [key])?;
            }
            conn.execute("DELETE FROM item WHERE repo = ?1 AND number = ?2", params![repo, number as i64])?;
        }
        for account in self.accounts()? {
            self.announce(Change::Items(account.id));
        }
        Ok(())
    }

    /// GitHub said the saved answer is still right.
    pub fn touch_page(&self, account: u64, key: &str) -> Result<()> {
        self.writer()
            .prepare_cached("UPDATE page SET fetched_at = ?3 WHERE account = ?1 AND key = ?2")?
            .execute(params![account as i64, key, now() as i64])?;
        Ok(())
    }

    // Small bits of app state, such as open tabs

    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let conn = self.reader();
        let text: Option<String> = conn
            .prepare_cached("SELECT value FROM setting WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?;
        Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
    }

    /// Keys and raw JSON text of the settings whose key starts with `prefix`, sorted by key.
    pub fn settings_starting_with(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        let conn = self.reader();
        let map_row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
        if let Some(upper) = next_prefix(prefix) {
            let mut q =
                conn.prepare_cached("SELECT key, value FROM setting WHERE key >= ?1 AND key < ?2 ORDER BY key")?;
            let rows = q.query_map(params![prefix, upper], map_row)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        } else {
            let mut q = conn.prepare_cached("SELECT key, value FROM setting WHERE key >= ?1 ORDER BY key")?;
            let rows = q.query_map(params![prefix], map_row)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        }
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.writer()
            .prepare_cached(
                "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
            )?
            .execute(params![key, serde_json::to_string(value)?])?;
        Ok(())
    }

    /// As `set_setting`, for one of `PLACES`: a list of pages of several accounts. Pages of an account that
    /// is signed out by now are left out, so a save that was on its way can't bring them back.
    pub fn set_places<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        debug_assert!(PLACES.contains(&key));
        let mut value = serde_json::to_value(value)?;
        let conn = self.writer();
        let accounts: Vec<i64> = conn
            .prepare_cached("SELECT id FROM account")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        keep_places(&mut value, |of| accounts.contains(&(of as i64)));
        conn.prepare_cached(
            "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
        )?
        .execute(params![key, value.to_string()])?;
        Ok(())
    }

    /// As `set_setting`, for something of one account. Does nothing once that is signed out.
    pub fn set_account_setting<T: Serialize>(&self, account: u64, key: &str, value: &T) -> Result<()> {
        self.writer()
            .prepare_cached(
                "INSERT INTO setting (key, value) SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM account WHERE id = ?3)
                 ON CONFLICT (key) DO UPDATE SET value = ?2",
            )?
            .execute(params![key, serde_json::to_string(value)?, account as i64])?;
        Ok(())
    }

    /// Whether a setting or a change in the outbox has this text in it.
    pub fn mentions(&self, text: &str) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM setting WHERE instr(value, ?1))
                       OR EXISTS (SELECT 1 FROM outbox WHERE instr(action, ?1))";
        Ok(self.reader().query_row(sql, [text], |r| r.get(0))?)
    }

    pub fn forget_setting(&self, key: &str) -> Result<()> {
        self.writer().execute("DELETE FROM setting WHERE key = ?1", [key])?;
        Ok(())
    }
}

/// Writes the file anew without its empty pages.
const COMPACT: &str = "VACUUM; PRAGMA wal_checkpoint(TRUNCATE);";

/// Settings that are only a cache of one account, whose number follows. They go when it signs out.
const CACHED_FOR_ACCOUNT: [&str; 12] = [
    "palette.",
    "find_recent:",
    "feed_filter:",
    "traffic:",
    "extra_scopes:",
    "live_events:",
    "gh_owners:",
    "bulk:",
    "inbox_alert:",
    "alerted:",
    "deleted-packages:",
    "asked-codespaces:",
];

/// Settings with lists of pages of all accounts.
const PLACES: [&str; 3] = ["history", "tabs", "watched-runs"];

/// Takes the pages of other accounts than those that stay out of the lists in `value`. Account 0 is this Mac.
fn keep_places(value: &mut serde_json::Value, stays: impl Fn(u64) -> bool) {
    let lists: Vec<&mut serde_json::Value> = match value {
        serde_json::Value::Object(o) => o.values_mut().collect(),
        list => vec![list],
    };
    for list in lists.into_iter().filter_map(|v| v.as_array_mut()) {
        list.retain(|item| {
            let of = item["account"].as_u64().or_else(|| item["place"]["account"].as_u64());
            of.is_none_or(|of| of == 0 || stays(of))
        });
    }
}

fn next_prefix(prefix: &str) -> Option<String> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(c) = chars.pop() {
        let next = if c == '\u{D7FF}' { Some('\u{E000}') } else { char::from_u32(c as u32 + 1) };
        if let Some(next) = next {
            chars.push(next);
            return Some(chars.into_iter().collect());
        }
    }
    None
}

fn connect(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // Set busy_timeout before PRAGMAs so opening a second connection during a write/VACUUM retries instead of failing.
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.set_prepared_statement_cache_capacity(64);
    Ok(conn)
}

/// The cache holds private repositories, so only this user may read it.
#[cfg(unix)]
fn private(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn private(_: &Path, _: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn open() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        for (id, login) in [(1, "ana"), (2, "ben")] {
            store.save_account(&User { id, login: login.into(), ..Default::default() }).unwrap();
        }
        (dir, store)
    }

    #[test]
    fn cache_expiry_waits_for_each_accounts_outbox() {
        let (_dir, store) = open();
        let key = "/repos/a/b/issues/7";
        for id in [1, 2] {
            store.save_page(id, key, r#"{"title":"orbit"}"#, None, None).unwrap();
            store.save_page(id, "inbox#1", "42", None, None).unwrap();
        }
        store.writer().execute("UPDATE page SET fetched_at=0, used_at=0", []).unwrap();
        store.writer().execute("INSERT INTO outbox(account,action,created_at) VALUES (1,'{}',0)", []).unwrap();
        assert_eq!(store.forget_old_pages(u64::MAX).unwrap(), 0);
        assert_eq!(store.forget_old_pages(60).unwrap(), 1);
        assert_eq!(store.search_local(1, "orbit").unwrap().len(), 1);
        assert!(store.search_local(2, "orbit").unwrap().is_empty());
        store.writer().execute("DELETE FROM outbox WHERE account=1", []).unwrap();
        assert_eq!(store.forget_old_pages(60).unwrap(), 1);
        assert!(store.search_local(1, "orbit").unwrap().is_empty());
        assert!(store.page(1, "inbox#1").unwrap().is_some());
        assert!(store.page(2, "inbox#1").unwrap().is_some());
    }

    #[test]
    fn pages_survive_a_restart_and_announce_real_changes_only() {
        let (dir, store) = open();
        let rx = store.changes();
        store.save_page(1, "k", "[1]", Some("\"a\""), None).unwrap();
        store.save_page(1, "k", "[1]", Some("\"a\""), None).unwrap();
        assert_eq!(rx.try_recv(), Ok(Change::Page(1, "k".into())));
        assert!(rx.try_recv().is_err(), "the same answer again is not a change");
        drop(store);

        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        assert_eq!(store.page_as::<Vec<u8>>(1, "k").unwrap(), Some(vec![1]));
        assert_eq!(store.page(2, "k").unwrap(), None, "accounts never see each other's pages");
    }

    #[test]
    fn expired_pages_stay_readable() {
        let (_dir, store) = open();
        for (account, key) in [(1, "k"), (1, "inbox#1"), (2, "k")] {
            store.save_page(account, key, "[1]", None, None).unwrap();
        }
        store.expire_pages(1).unwrap();
        let page = |account, key| store.page(account, key).unwrap().unwrap();
        assert_eq!((page(1, "k").fetched_at, page(1, "k").body.as_str()), (0, "[1]"));
        assert!(page(1, "inbox#1").fetched_at > 0 && page(2, "k").fetched_at > 0);
    }

    #[test]
    fn signing_out_erases_the_account_from_disk() {
        let (dir, store) = open();
        store.save_page(1, "k", "\"very-secret-text\"", None, None).unwrap();
        store.save_page(2, "k", "\"other\"", None, None).unwrap();
        store.remove_account(1).unwrap();
        assert_eq!(store.accounts().unwrap().len(), 1);
        assert!(store.page(1, "k").unwrap().is_none() && store.page(2, "k").unwrap().is_some());
        for file in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(16).any(|w| w == b"very-secret-text"));
        }
    }

    #[test]
    fn a_renamed_repository_keeps_its_pages_and_drafts() {
        let (_dir, store) = open();
        let pages =
            ["/repos/o/a", "/repos/o/a/pulls?page=1", "html:/repos/o/a/readme", "/repos/o/ab", "/repos/o/a.b/x"];
        for key in pages {
            store.save_page(1, key, "{}", Some("tag"), None).unwrap();
        }
        store.set_setting("draft:1:o/a#5", &"mine").unwrap();
        store.set_setting("draft:1:o/ab#5", &"other").unwrap();
        store.rename_repo("o/a", "p/b").unwrap();
        let has = |key: &str| store.page(1, key).unwrap().is_some();
        assert!(has("/repos/p/b") && has("/repos/p/b/pulls?page=1") && has("html:/repos/p/b/readme"));
        assert!(has("/repos/o/ab") && has("/repos/o/a.b/x") && !has("/repos/o/a"));
        assert_eq!(store.page(1, "/repos/p/b").unwrap().unwrap().etag, None);
        assert_eq!(store.setting::<String>("draft:1:p/b#5").unwrap().as_deref(), Some("mine"));
        assert_eq!(store.setting::<String>("draft:1:o/ab#5").unwrap().as_deref(), Some("other"));
        store.forget_repo("p/b").unwrap();
        assert!(!has("/repos/p/b") && !has("/repos/p/b/pulls?page=1") && has("/repos/o/ab"));
    }

    #[test]
    fn pages_under_matches_literal_prefix_without_wildcards() {
        let (_dir, store) = open();
        for key in [
            "graphql:ProjectItems:a_b/1:{\"q\":1}",
            "graphql:ProjectItems:aXb/1:{\"q\":1}",
            "graphql:ProjectItems:a%b/1:{\"q\":1}",
            "graphql:ProjectItems:a%b/1:{\"q\":2}",
            "graphql:ProjectItems:aZZb/1:{\"q\":1}",
        ] {
            store.save_page(1, key, "{}", None, None).unwrap();
        }
        store.save_page(2, "graphql:ProjectItems:a_b/1:{\"q\":1}", "{}", None, None).unwrap();

        let under_underscore = store.pages_under(1, "graphql:ProjectItems:a_b/1:").unwrap();
        assert_eq!(under_underscore.len(), 1);
        assert_eq!(under_underscore[0].key, "graphql:ProjectItems:a_b/1:{\"q\":1}");

        let under_percent = store.pages_under(1, "graphql:ProjectItems:a%b/1:").unwrap();
        assert_eq!(under_percent.len(), 2);
        assert!(under_percent.iter().all(|p| p.key.starts_with("graphql:ProjectItems:a%b/1:")));
    }

    #[test]
    fn signing_out_leaves_no_trace_of_visited_pages_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        for (id, login) in [(1, "ana"), (2, "bo")] {
            store.save_account(&User { id, login: login.into(), ..Default::default() }).unwrap();
        }
        let visit = |account: u64, title: &str| serde_json::json!({ "place": { "account": account, "route": { "repo": title } }, "title": title });
        let history =
            serde_json::json!({ "entries": [visit(1, "secret-plan"), visit(2, "bo-stays"), visit(0, "on-disk")] });
        let tabs = serde_json::json!({ "places": [{ "account": 1, "route": "secret-tab" }, { "account": 2, "route": "bo-tab" }], "active": 1 });
        store.set_places("history", &history).unwrap();
        store.set_places("tabs", &tabs).unwrap();
        store.set_account_setting(1, "palette.1", &"secret-pick").unwrap();
        store.set_account_setting(1, "find_recent:1", &["secret-recent"]).unwrap();
        store.set_account_setting(1, "find_recent:1", &["secret-recent"]).unwrap();
        store.set_account_setting(2, "find_recent:2", &["bo-recent"]).unwrap();
        store.set_account_setting(2, "palette.2", &"bo-pick").unwrap();
        store.set_setting("palette.12", &"another").unwrap();
        let runs = serde_json::json!([{ "account": 1, "repo": "secret-run" }, { "account": 2, "repo": "bo-run" }]);
        store.set_setting("watched-runs", &runs).unwrap();
        store.set_setting("draft:1:o/a#5", &"my draft").unwrap();
        store.set_setting("search_look:1:is:open", &"secret-look").unwrap();
        store.set_setting("merge_method:1:o/a", &"secret-method").unwrap();
        store.set_setting("started:1:o/a:ci.yml", &"secret-input").unwrap();
        store.set_setting("search_look:12:is:open", &"other-look").unwrap();

        store.remove_account(1).unwrap();
        // Saves that were on their way at that moment.
        store.set_places("history", &history).unwrap();
        store.set_places("tabs", &tabs).unwrap();
        store.set_account_setting(1, "palette.1", &"secret-pick").unwrap();
        store.set_account_setting(1, "find_recent:1", &["secret-recent"]).unwrap();

        let mut on_disk = String::new();
        for file in std::fs::read_dir(dir.path()).unwrap() {
            on_disk += &String::from_utf8_lossy(&std::fs::read(file.unwrap().path()).unwrap());
        }
        assert!(!on_disk.contains("secret-"));
        for kept in ["bo-stays", "on-disk", "bo-tab", "bo-pick", "another", "my draft", "other-look", "bo-run"] {
            assert!(on_disk.contains(kept), "{kept}");
        }
        assert_eq!(store.setting::<String>("palette.1").unwrap(), None);
    }

    #[test]
    fn settings_starting_with_matches_literal_prefix_in_order() {
        let (_dir, store) = open();
        for (key, value) in [
            ("draft:2:b/c#1", "second"),
            ("draft:1:a/b#1", "first"),
            ("draft_other:1", "not-a-match"),
            ("draft%:1", "percent-key"),
            ("other:1", "unrelated"),
        ] {
            store.set_setting(key, &value).unwrap();
        }
        let drafts = store.settings_starting_with("draft:").unwrap();
        assert_eq!(
            drafts,
            vec![("draft:1:a/b#1".into(), "\"first\"".into()), ("draft:2:b/c#1".into(), "\"second\"".into()),]
        );
        let with_percent = store.settings_starting_with("draft%:").unwrap();
        assert_eq!(with_percent, vec![("draft%:1".into(), "\"percent-key\"".into())]);
    }

    #[cfg(unix)]
    #[test]
    fn only_this_user_can_read_the_cache() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _store) = open();
        for file in std::fs::read_dir(dir.path()).unwrap() {
            let mode = file.as_ref().unwrap().metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{:?}", file.unwrap().path());
        }
    }
}
