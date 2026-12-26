//! Repositories whose pages are kept for reading offline.
use rusqlite::params;

use crate::{Change, Result, Store, now};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub account: u64,
    pub repo: String,
    /// What is kept of it. `sync` knows what it means.
    pub what: String,
    /// When all of it was brought up to date. `None` until that worked once.
    pub synced_at: Option<u64>,
}

/// Saved answers about the repository in `pin.repo`. GraphQL's keys have the owner and the name apart.
/// One of a repository whose name begins alike can be among them, and is then kept a little longer.
pub(crate) const ABOUT_PIN: &str = "(instr(lower(page.key), lower(pin.repo))
    OR (page.key LIKE 'graphql:%'
        AND instr(lower(page.key), lower('\"owner\":\"' || substr(pin.repo, 1, instr(pin.repo, '/') - 1) || '\"'))
        AND instr(lower(page.key), lower('\"name\":\"' || substr(pin.repo, instr(pin.repo, '/') + 1) || '\"'))))";

impl Store {
    pub fn pins(&self) -> Result<Vec<Pin>> {
        let conn = self.reader();
        let mut q = conn.prepare_cached("SELECT account, repo, what, synced_at FROM pinned ORDER BY account, repo")?;
        let rows = q.query_map([], |r| {
            Ok(Pin {
                account: r.get::<_, i64>(0)? as u64,
                repo: r.get(1)?,
                what: r.get(2)?,
                synced_at: r.get::<_, Option<i64>>(3)?.map(|at| at as u64),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps `what` of a repository, or stops keeping it. The pages stay until they are old.
    pub fn set_pin(&self, account: u64, repo: &str, what: &str, on: bool) -> Result<()> {
        let sql = match on {
            true => "INSERT OR IGNORE INTO pinned (account, repo, what) VALUES (?1, ?2, ?3)",
            false => "DELETE FROM pinned WHERE account = ?1 AND repo = ?2 AND what = ?3",
        };
        self.writer().execute(sql, params![account as i64, repo, what])?;
        self.announce(Change::Pins);
        Ok(())
    }

    /// `at` is when the work began: what changed during it counts as new the next time.
    pub fn pin_synced(&self, pin: &Pin, at: u64) -> Result<()> {
        let sql = "UPDATE pinned SET synced_at = ?4 WHERE account = ?1 AND repo = ?2 AND what = ?3";
        self.writer().execute(sql, params![pin.account as i64, pin.repo, pin.what, at.min(now()) as i64])?;
        self.announce(Change::Pins);
        Ok(())
    }

    /// How many saved answers there are about a repository, and their size.
    pub fn pin_size(&self, account: u64, repo: &str) -> Result<(usize, u64)> {
        let sql = format!(
            "SELECT count(*), coalesce(sum(length(CAST(body AS BLOB))), 0)
             FROM page, (SELECT ?2 AS repo) AS pin WHERE page.account = ?1 AND {ABOUT_PIN}"
        );
        // It reads the whole cache, so it stays off the connection that pages are read with.
        let conn = self.search.lock().unwrap_or_else(|e| e.into_inner());
        let of = |r: &rusqlite::Row<'_>| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as u64));
        Ok(conn.query_row(&sql, params![account as i64, repo], of)?)
    }
}

#[test]
fn a_pin_keeps_its_old_pages() {
    let (_dir, store) = crate::tests::open();
    let graph = r#"graphql:Discussion:{"name":"b","number":1,"owner":"A"}"#;
    for key in ["/repos/a/b/issues/1", graph, "/repos/a/other/issues/1"] {
        store.save_page(1, key, "[]", None, None).unwrap();
    }
    store.set_pin(1, "a/b", "threads", true).unwrap();
    assert_eq!(store.pin_size(1, "a/b").unwrap(), (2, 4));
    store.writer().execute("UPDATE page SET fetched_at = 0, used_at = 0", []).unwrap();
    assert_eq!(store.forget_old_pages(1).unwrap(), 1);
    let pin = store.pins().unwrap().remove(0);
    assert_eq!(pin.synced_at, None);
    store.pin_synced(&pin, 5).unwrap();
    assert_eq!(store.pins().unwrap()[0].synced_at, Some(5));
    store.set_pin(1, "A/B", "threads", false).unwrap();
    assert_eq!(store.forget_old_pages(1).unwrap(), 2);
}
