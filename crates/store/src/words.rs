//! Index only known page shapes. Never make an unreadable answer prevent caching.
use rusqlite::{Connection, Result, params};
use serde_json::Value;

pub(super) fn replace(db: &Connection, account: i64, key: &str, body: &str) -> Result<()> {
    db.prepare_cached("DELETE FROM word_source WHERE account=? AND key=?")?.execute(params![account, key])?;
    let add = |repo: &str, kind: &str, number: Option<u64>, title: &str, text: &str, value: &Value| -> Result<()> {
        if title.is_empty() && text.is_empty() {
            return Ok(());
        }
        let author =
            ["/user/login", "/author/login", "/commit/author/name"].iter().find_map(|p| value.pointer(p)?.as_str());
        let updated = ["/updated_at", "/updatedAt", "/createdAt", "/published_at", "/commit/author/date"]
            .iter()
            .find_map(|p| value.pointer(p)?.as_str());
        let id =
            db.prepare_cached("INSERT INTO word_source(account,key) VALUES (?,?)")?.insert(params![account, key])?;
        db.prepare_cached(
            "INSERT INTO words(rowid,account,kind,repo,number,title,body,author,updated) VALUES (?,?,?,?,?,?,?,?,?)",
        )?
        .execute(params![id, account, kind, repo, number.map(|n| n as i64), title, text, author, updated])?;
        Ok(())
    };
    if let Some((operation, vars)) = key.strip_prefix("graphql:").and_then(|s| s.split_once(':')) {
        if !matches!(operation, "Discussion" | "DiscussionComments" | "Discussions" | "DiscussionsAbout") {
            return Ok(());
        }
        let (Ok(v), Ok(data)) = (serde_json::from_str::<Value>(vars), serde_json::from_str::<Value>(body)) else {
            return Ok(());
        };
        let (Some(owner), Some(name)) = (v["owner"].as_str(), v["name"].as_str()) else { return Ok(()) };
        let repo = format!("{owner}/{name}");
        // A list may be the only cached copy of a discussion that has not been opened.
        if matches!(operation, "Discussions" | "DiscussionsAbout") {
            let repository = &data["repository"];
            let pinned = nodes(&repository["pinnedDiscussions"]).map(|pin| &pin["discussion"]);
            for row in nodes(&repository["discussions"]).chain(pinned) {
                if let Some(n) = row["number"].as_u64() {
                    add(&repo, "discussion", Some(n), string(&row["title"]), "", row)?;
                }
            }
            return Ok(());
        }
        let Some(n) = v["number"].as_u64() else { return Ok(()) };
        let d = &data["repository"]["discussion"];
        let index = |x: &Value| add(&repo, "discussion", Some(n), string(&x["title"]), string(&x["body"]), x);
        index(d)?;
        for comment in nodes(&d["comments"]) {
            index(comment)?;
            for reply in nodes(&comment["replies"]) {
                index(reply)?;
            }
        }
        return Ok(());
    }
    let path = key.strip_prefix("application/vnd.github.html+json:").unwrap_or(key);
    let Some(path) = path.strip_prefix("/repos/") else { return Ok(()) };
    let parts: Vec<_> = path.split(['?', '#']).next().unwrap_or_default().split('/').collect();
    let [owner, name, section, rest @ ..] = parts.as_slice() else { return Ok(()) };
    let repo = format!("{owner}/{name}");
    if *section == "readme" {
        let mut visible = String::new();
        let mut tag = false;
        for c in body.chars() {
            match c {
                '<' => tag = true,
                '>' => {
                    tag = false;
                    visible.push(' ')
                }
                _ if !tag => visible.push(c),
                _ => {}
            }
        }
        return add(&repo, "readme", None, "README", &visible, &Value::Null);
    }
    if !matches!(*section, "issues" | "pulls" | "releases" | "commits") {
        return Ok(());
    }
    let Ok(data) = serde_json::from_str::<Value>(body) else { return Ok(()) };
    for x in data.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(&data)) {
        let n = x["number"].as_u64().or_else(|| rest.first()?.parse().ok());
        let text = string(&x["body"]);
        match (*section, rest) {
            ("commits", _) | ("pulls", [_, "commits"]) => {
                add(&repo, "commit", None, string(&x["sha"]), string(&x["commit"]["message"]), x)?
            }
            ("releases", _) => {
                add(&repo, "release", None, x["name"].as_str().unwrap_or_else(|| string(&x["tag_name"])), text, x)?
            }
            ("issues" | "pulls", [] | [_] | [_, "timeline" | "comments" | "reviews"]) if n.is_some() => {
                let kind = if *section == "pulls" || x.get("pull_request").is_some() { "pr" } else { "issue" };
                add(&repo, kind, n, string(&x["title"]), text, x)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

#[test]
fn words_follow_pages_and_accounts() {
    let (_dir, store) = crate::tests::open();
    let key = "/repos/acme/test/issues/7";
    let count = || {
        store
            .reader()
            .query_row("SELECT count(*) FROM words WHERE words MATCH 'cafe'", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    for id in [1, 2] {
        store.save_page(id, key, r#"{"title":"Café"}"#, None, None).unwrap();
    }
    assert_eq!(count(), 2);
    store.save_page(1, key, "{}", None, None).unwrap();
    assert_eq!(count(), 1);
    store.remove_account(2).unwrap();
    assert_eq!(count(), 0);
}

#[derive(Debug)]
pub struct LocalHit {
    pub key: String,
    pub repo: String,
    pub kind: String,
    pub number: Option<u64>,
    pub title: String,
    pub author: Option<String>,
    /// Matches in this plain text are surrounded by U+0002 and U+0003.
    pub excerpt: String,
}

impl crate::Store {
    /// Treat each word literally, even when it is an FTS operator.
    pub fn search_local(&self, account: u64, query: &str) -> crate::Result<Vec<LocalHit>> {
        let (mut repo, mut author, mut kind) = (None, None, None);
        let mut terms = Vec::new();
        for word in query.split_whitespace() {
            match word.split_once(':') {
                Some(("repo", x)) => repo = Some(x),
                Some(("author", x)) => author = Some(x),
                Some(("is", x)) => kind = Some(x),
                _ if word.chars().any(char::is_alphanumeric) => {
                    terms.push(format!("\"{}\"", word.replace('"', "\"\"")))
                }
                _ => {}
            }
        }
        if terms.is_empty() {
            return Ok(vec![]);
        }
        let db = self.search.lock().unwrap_or_else(|e| e.into_inner());
        // Walk the most recently indexed documents first. Ranking every hit
        // before LIMIT makes a common word expensive on a large cache.
        // GitHub serves PR conversation comments through the issue timeline.
        // The Pull answer may have arrived after the timeline was indexed.
        let mut stmt = db.prepare_cached(
            "SELECT s.key,words.repo,
             CASE WHEN words.kind='issue' AND (i.is_pr=1 OR EXISTS(
                 SELECT 1 FROM page WHERE account=s.account AND key='/repos/'||words.repo||'/pulls/'||words.number
             )) THEN 'pr' ELSE words.kind END AS result_kind,
             words.number,words.title,words.author,snippet(words,-1,char(2),char(3),'…',24)
             FROM words JOIN word_source s ON s.id=words.rowid
             LEFT JOIN item i ON words.kind='issue' AND i.account=s.account AND i.repo=words.repo AND i.number=words.number
             WHERE words MATCH ?1 AND words.account=?2
             AND (?3 IS NULL OR words.repo=?3 COLLATE NOCASE)
             AND (?4 IS NULL OR words.author=?4 COLLATE NOCASE)
             AND (?5 IS NULL OR result_kind=?5 COLLATE NOCASE)
             ORDER BY words.rowid DESC LIMIT 50",
        )?;
        let rows = stmt.query_map(params![terms.join(" "), account as i64, repo, author, kind], |r| {
            Ok(LocalHit {
                key: r.get(0)?,
                repo: r.get(1)?,
                kind: r.get(2)?,
                number: r.get::<_, Option<i64>>(3)?.map(|n| n as u64),
                title: r.get(4)?,
                author: r.get(5)?,
                excerpt: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_>>()?)
    }
}

#[test]
fn filtered_search_is_private_and_marks_matches() {
    let (_dir, store) = crate::tests::open();
    for id in [1, 2] {
        store
            .save_page(
                id,
                "/repos/acme/test/issues/7/timeline?per_page=100",
                r#"[{"body":"A café nearby","user":{"login":"Ana"}}]"#,
                None,
                None,
            )
            .unwrap();
    }
    let hits = store.search_local(1, "repo:Acme/test cafe author:ana is:issue").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].number, Some(7));
    assert!(hits[0].excerpt.contains("\x02café\x03"));
    for query in ["cafe author:ben", "cafe is:pr", "cafe repo:other/test", "OR \" *"] {
        assert!(store.search_local(1, query).unwrap().is_empty());
    }
}

#[test]
#[ignore = "100,000-text local search benchmark"]
fn large_cache() {
    let (dir, store) = crate::tests::open();
    for page in 0..1000 {
        let rows:Vec<_>=(0..100).map(|n|serde_json::json!({"number":page*100+n+1,"title":"Fix the parser","body":format!("Some shared text with an individual word entry{} and more details about the change.",page*100+n),"user":{"login":"ana"}})).collect();
        store
            .save_page(
                1,
                &format!("/repos/acme/test/issues?page={page}"),
                &serde_json::to_string(&rows).unwrap(),
                None,
                None,
            )
            .unwrap();
    }
    for q in ["entry302", "parser", "repo:acme/test author:ana is:issue shared"] {
        let mut times = Vec::new();
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let hits = store.search_local(1, q).unwrap();
            times.push(start.elapsed());
            assert_eq!(hits.len(), if q == "entry302" { 1 } else { 50 });
        }
        times.sort();
        eprintln!("{q} median {:?}", times[2]);
    }
    let size: u64 = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().metadata().unwrap().len()).sum();
    eprintln!("cache bytes {size}");
    assert!(size < 500_000_000);
}

#[test]
fn pull_conversation_is_found_even_when_the_timeline_arrived_first() {
    let (_dir, store) = crate::tests::open();
    store.save_page(1, "/repos/o/r/issues/5/timeline?per_page=100", r#"[{"body":"reviewed"}]"#, None, None).unwrap();
    store.save_page(1, "/repos/o/r/pulls/5", r#"{"title":"changes"}"#, None, None).unwrap();
    assert_eq!(store.search_local(1, "is:pr reviewed").unwrap().len(), 1);
    assert!(store.search_local(1, "is:issue reviewed").unwrap().is_empty());
}

#[test]
fn discussion_lists_and_pins_can_be_searched_before_opening_a_thread() {
    let (_dir, store) = crate::tests::open();
    let list = r#"graphql:Discussions:{"owner":"a","name":"b","after":"cursor"}"#;
    let about = r#"graphql:DiscussionsAbout:{"owner":"a","name":"b"}"#;
    let body = r#"{"repository":{"discussions":{"nodes":[null,{"number":42,"title":"Orbital flight","author":{"login":"ana"}}]}}}"#;
    let pins =
        r#"{"repository":{"pinnedDiscussions":{"nodes":[{"discussion":{"number":17,"title":"Orbital velocity"}}]}}}"#;
    store.save_page(1, list, body, None, None).unwrap();
    store.save_page(1, about, pins, None, None).unwrap();
    let hits = store.search_local(1, "is:discussion repo:a/b orbital").unwrap();
    assert_eq!(hits.iter().map(|hit| hit.number).collect::<Vec<_>>(), [Some(17), Some(42)]);
    assert_eq!(store.search_local(1, "author:ana orbital").unwrap().len(), 1);
    assert!(store.search_local(2, "orbital").unwrap().is_empty());
    store.save_page(1, list, "{}", None, None).unwrap();
    assert_eq!(store.search_local(1, "orbital").unwrap().len(), 1);
    store.clear_cached_pages(1, "Discussions").unwrap();
    assert!(store.search_local(1, "orbital").unwrap().is_empty());
}
