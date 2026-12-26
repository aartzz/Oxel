//! Counts cached response bodies. Other tables, especially local drafts, are never cleared here.
use crate::{COMPACT, Result, Store};
use rusqlite::params;

#[derive(Clone, Debug)]
pub struct Usage {
    pub account: u64,
    pub login: String,
    pub category: String,
    pub pages: usize,
    pub bytes: u64,
    pub waiting: bool,
}

const CATEGORY: &str = "CASE
    WHEN key LIKE 'inbox#%' THEN 'Inbox sync'
    WHEN key LIKE '/search/%' OR key LIKE 'graphql:%Search:%' THEN 'Search results'
    WHEN key LIKE 'graphql:Discussion%' THEN 'Discussions'
    WHEN key LIKE '%/actions/%' OR key LIKE 'text:%' THEN 'Actions and logs'
    WHEN key LIKE '%/contents/%' THEN 'Files and commits'
    WHEN key LIKE '%/issues/%' OR key LIKE '%/pulls/%'
      OR key LIKE '%/issues' OR key LIKE '%/issues?%' OR key LIKE '%/issues#%'
      OR key LIKE '%/pulls' OR key LIKE '%/pulls?%' OR key LIKE '%/pulls#%'
      OR key LIKE 'graphql:PullExtra:%' OR key LIKE 'graphql:IssueExtra:%' THEN 'Issues and pull requests'
    WHEN key LIKE '%/releases%' THEN 'Releases'
    WHEN key LIKE '%/readme%' OR key LIKE '%/git/%' OR key LIKE '%/commits%' THEN 'Files and commits'
    ELSE 'Other responses' END";

/// Smaller than this, a file isn't worth writing anew.
const WORTH: i64 = 20 << 20;

impl Store {
    /// Gives space back to the system when more than half of the file is empty. Returns whether it did.
    pub fn shrink(&self) -> Result<bool> {
        self.shrink_from(WORTH)
    }

    fn shrink_from(&self, worth: i64) -> Result<bool> {
        let conn = self.writer();
        let number = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0));
        let (all, free, size) = (number("page_count")?, number("freelist_count")?, number("page_size")?);
        if free * 2 <= all || all * size < worth {
            return Ok(false);
        }
        conn.execute_batch(COMPACT)?;
        Ok(true)
    }

    pub fn cache_usage(&self) -> Result<Vec<Usage>> {
        let db = self.search.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = db.prepare(&format!(
            "SELECT p.account,a.login,{CATEGORY},count(*),sum(length(CAST(body AS BLOB))),
            EXISTS(SELECT 1 FROM outbox WHERE account=p.account)
            FROM page p JOIN account a ON p.account=a.id GROUP BY p.account,3 ORDER BY a.login,5 DESC"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok(Usage {
                account: r.get::<_, i64>(0)? as u64,
                login: r.get(1)?,
                category: r.get(2)?,
                pages: r.get::<_, i64>(3)? as usize,
                bytes: r.get::<_, i64>(4)? as u64,
                waiting: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Recheck pending edits in the same statement, even if the settings page was left open.
    pub fn clear_cached_pages(&self, account: u64, category: &str) -> Result<usize> {
        let sql = format!(
            "DELETE FROM page WHERE account=?1 AND key NOT LIKE 'inbox#%' AND ({CATEGORY})=?2
            AND NOT EXISTS(SELECT 1 FROM outbox WHERE account=?1)"
        );
        Ok(self.writer().execute(&sql, params![account as i64, category])?)
    }
}

#[test]
fn clearing_thread_lists_includes_paginated_collections_but_keeps_similarly_named_files() {
    let (_dir, store) = crate::tests::open();
    for suffix in ["issues", "issues?state=open#2", "pulls", "pulls?page=1", "pulls#2", "issues/5"] {
        store.save_page(1, &format!("/repos/a/b/{suffix}"), "[]", None, None).unwrap();
    }
    let file = "/repos/a/b/contents/docs/issues/README.md";
    store.save_page(1, file, "[]", None, None).unwrap();
    let kind = "Issues and pull requests";
    assert_eq!(store.cache_usage().unwrap().iter().find(|u| u.category == kind).unwrap().pages, 6);
    assert_eq!(store.clear_cached_pages(1, kind).unwrap(), 6);
    assert!(store.page(1, file).unwrap().is_some());
}

#[test]
fn clear_only_the_chosen_account_and_category() {
    let (_dir, store) = crate::tests::open();
    for id in [1, 2] {
        store.save_page(id, "/repos/a/b/issues/1", r#"{"title":"needle"}"#, None, None).unwrap();
        store.save_page(id, "/repos/a/b/releases", "[]", None, None).unwrap();
        store.save_page(id, "inbox#1", "42", None, None).unwrap();
    }
    store.set_setting("draft:1:a/b#1", &"mine").unwrap();
    let rows = store.cache_usage().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].bytes, 18);
    let kind = "Issues and pull requests";
    store.writer().execute("INSERT INTO outbox(account,action,created_at) VALUES (2,'{}',0)", []).unwrap();
    assert_eq!(store.clear_cached_pages(2, kind).unwrap(), 0);
    assert_eq!(store.clear_cached_pages(1, kind).unwrap(), 1);
    assert_eq!(store.clear_cached_pages(1, "Inbox sync").unwrap(), 0);
    assert_eq!(store.search_local(2, "needle").unwrap().len(), 1);
    assert!(store.search_local(1, "needle").unwrap().is_empty());
    assert!(store.page(1, "/repos/a/b/releases").unwrap().is_some());
    assert!(store.mentions("mine").unwrap());
}

#[test]
fn a_file_that_is_mostly_empty_gets_smaller() {
    let (dir, store) = crate::tests::open();
    let size = || std::fs::metadata(dir.path().join("oxel.db")).unwrap().len();
    for n in 0..40 {
        let body = format!("{:?}", "x".repeat(50_000));
        store.save_page(1, &format!("/repos/a/b/releases/{n}"), &body, None, None).unwrap();
    }
    assert!(!store.shrink_from(0).unwrap());
    store.clear_cached_pages(1, "Releases").unwrap();
    assert!(!store.shrink().unwrap(), "a small file isn't worth it");
    assert!(store.shrink_from(0).unwrap());
    assert!(size() < 500_000, "{}", size());
}
