use crate::Want;
use serde_json::{Value, json};

pub fn queue(repo: &str, branch: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    Want::Graph {
        name: "MergeQueue".into(),
        variables: json!({ "owner":owner,"name":name,"branch":branch }).to_string().replace('#', "\\u0023"),
        query: r#"query MergeQueue($owner:String!, $name:String!, $branch:String!) {
 repository(owner:$owner,name:$name) {
 viewerPermission isArchived
 mergeQueue(branch:$branch) {
 id url nextEntryEstimatedTimeToMerge configuration { __typename }
 entries(first:100) { totalCount pageInfo { hasNextPage endCursor } nodes {
 id position state enqueuedAt estimatedTimeToMerge jump solo enqueuer { login avatarUrl }
 headCommit { oid statusCheckRollup { state } }
 pullRequest { id number title isDraft author { login avatarUrl } headRefOid viewerCanUpdate }
 } }
 }
 }
 }"#
        .into(),
    }
}

pub(crate) fn patch(doc: &mut Value, id: &str, queued: bool, jump: bool) {
    let Some(q) = doc.pointer_mut("/repository/mergeQueue").filter(|v| v.is_object()) else { return };
    let Some(rows) = q.pointer_mut("/entries/nodes").and_then(Value::as_array_mut) else { return };
    if queued && !jump {
        return;
    }
    rows.sort_by_key(|v| v["position"].as_u64().unwrap_or(u64::MAX));
    let Some(index) = rows.iter().position(|v| v["pullRequest"]["id"].as_str() == Some(id)) else { return };
    let mut row = rows.remove(index);
    if queued {
        row["jump"] = json!(true);
        rows.insert(0, row);
    }
    for (i, row) in rows.iter_mut().enumerate().filter(|(_, v)| v.is_object()) {
        row["position"] = json!(i + 1);
        row["estimatedTimeToMerge"] = Value::Null;
    }
    if !queued && let Some(n) = q["entries"]["totalCount"].as_u64() {
        q["entries"]["totalCount"] = json!(n.saturating_sub(1));
    }
    q["nextEntryEstimatedTimeToMerge"] = Value::Null;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(doc: &Value) -> Vec<(u64, &str)> {
        let rows = doc["repository"]["mergeQueue"]["entries"]["nodes"].as_array().unwrap();
        rows.iter().map(|r| (r["position"].as_u64().unwrap(), r["pullRequest"]["id"].as_str().unwrap())).collect()
    }

    #[test]
    fn jumping_and_leaving_move_the_others_along() {
        let row = |position, id| json!({ "position": position, "pullRequest": { "id": id } });
        let entries = json!({ "totalCount": 3, "nodes": [row(1, "a"), row(2, "b"), row(3, "c")] });
        let mut doc = json!({ "repository": { "mergeQueue": { "entries": entries } } });
        patch(&mut doc, "c", true, true);
        assert_eq!(order(&doc), [(1, "c"), (2, "a"), (3, "b")]);
        patch(&mut doc, "a", false, false);
        assert_eq!(order(&doc), [(1, "c"), (2, "b")]);
        assert_eq!(doc["repository"]["mergeQueue"]["entries"]["totalCount"], 2);
        patch(&mut doc, "unknown", false, false);
        assert_eq!(order(&doc).len(), 2);
    }
}
