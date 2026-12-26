use serde_json::Value;

#[derive(Debug, Default)]
pub struct Queue {
    pub write: bool,
    pub total: Option<u64>,
    pub next: Option<u64>,
    pub rows: Vec<Entry>,
}

#[derive(Debug)]
pub struct Entry {
    pub position: Option<u64>,
    pub number: u64,
    pub title: String,
    pub id: String,
    pub sha: String,
    pub author: String,
    pub by: String,
    pub at: String,
    pub state: String,
    pub checks: String,
    pub jump: bool,
    pub solo: bool,
    pub eta: Option<u64>,
}

impl Queue {
    /// Only an explicit null says the branch has no queue.
    pub fn read(doc: &Value) -> Result<Option<Self>, &'static str> {
        let repo = &doc["repository"];
        let missing = "GitHub didn't return the merge queue details.";
        let q = repo.get("mergeQueue").ok_or(missing)?;
        if q.is_null() {
            return Ok(None);
        }
        let entries = &q["entries"];
        let total = entries["totalCount"].as_u64();
        let mut rows = Vec::new();
        for v in entries["nodes"].as_array().ok_or(missing)? {
            let pr = &v["pullRequest"];
            let string = |s: &Value| s.as_str().unwrap_or_default().to_owned();
            rows.push(Entry {
                position: v["position"].as_u64(),
                number: pr["number"].as_u64().filter(|n| *n > 0).ok_or(missing)?,
                title: string(&pr["title"]),
                id: string(&pr["id"]),
                sha: string(&pr["headRefOid"]),
                author: string(&pr["author"]["login"]),
                by: string(&v["enqueuer"]["login"]),
                at: string(&v["enqueuedAt"]),
                state: string(&v["state"]),
                checks: string(&v["headCommit"]["statusCheckRollup"]["state"]),
                jump: v["jump"] == true,
                solo: v["solo"] == true,
                eta: v["estimatedTimeToMerge"].as_u64(),
            });
        }
        if rows.is_empty() && (total != Some(0) || entries["pageInfo"]["hasNextPage"] == true) {
            return Err(missing);
        }
        rows.sort_by_key(|v| v.position.unwrap_or(u64::MAX));
        Ok(Some(Self {
            write: repo["isArchived"] == false
                && matches!(repo["viewerPermission"].as_str(), Some("ADMIN" | "MAINTAIN" | "WRITE")),
            total,
            next: q["nextEntryEstimatedTimeToMerge"].as_u64(),
            rows,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn queue_answers() {
        let read = |entries| {
            Queue::read(
                &json!({"repository":{"viewerPermission":"READ","isArchived":false,"mergeQueue":{"entries":entries}}}),
            )
        };
        assert!(Queue::read(&json!({"repository":{"mergeQueue":null}})).unwrap().is_none());
        assert!(read(json!({"nodes":null})).is_err());
        assert!(read(json!({"nodes":[],"totalCount":0})).unwrap().unwrap().rows.is_empty());
        let q=read(json!({"nodes":[{"position":2,"pullRequest":{"number":9,"viewerCanUpdate":true}},{"position":1,"pullRequest":{"number":4,"author":null}}]})).unwrap().unwrap();
        assert!(!q.write);
        assert_eq!(q.rows[0].number, 4);
    }
}
