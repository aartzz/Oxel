//! Serde models for GitHub code browsing (trees, contents, commits, refs, releases, blame, search).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    lists::CheckState,
    models::{CommitDetail, CommitItem, GitActor, Parent, PullFile, Repository, User},
};

fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TreeEntry {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub mode: String,
    /// `"blob"`, `"tree"`, or `"commit"` (submodule).
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitTree {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    pub tree: Vec<TreeEntry>,
    #[serde(deserialize_with = "null_default")]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentEntry {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    pub size: u64,
    /// `"file"`, `"dir"`, `"symlink"`, or `"submodule"`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    pub download_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitStats {
    #[serde(deserialize_with = "null_default")]
    pub total: u64,
    #[serde(deserialize_with = "null_default")]
    pub additions: u64,
    #[serde(deserialize_with = "null_default")]
    pub deletions: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitFull {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub author: Option<User>,
    pub committer: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub commit: CommitDetail,
    #[serde(deserialize_with = "null_default")]
    pub parents: Vec<Parent>,
    pub stats: Option<CommitStats>,
    #[serde(deserialize_with = "null_default")]
    pub files: Vec<PullFile>,
}

impl CommitFull {
    pub fn title(&self) -> &str {
        self.commit.message.lines().next().unwrap_or("").trim_end()
    }

    pub fn description(&self) -> Option<&str> {
        let (_, rest) = self.commit.message.split_once('\n')?;
        let trimmed = rest.trim();
        if trimmed.is_empty() { None } else { Some(trimmed) }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CompareResult {
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub ahead_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub behind_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub total_commits: u64,
    #[serde(deserialize_with = "null_default")]
    pub base_commit: CommitItem,
    #[serde(deserialize_with = "null_default")]
    pub merge_base_commit: CommitItem,
    #[serde(deserialize_with = "null_default")]
    pub commits: Vec<CommitItem>,
    #[serde(deserialize_with = "null_default")]
    pub files: Vec<PullFile>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RefCommit {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchSummary {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub protected: bool,
    #[serde(deserialize_with = "null_default")]
    pub commit: RefCommit,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TagItem {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub commit: RefCommit,
    #[serde(deserialize_with = "null_default")]
    pub zipball_url: String,
    #[serde(deserialize_with = "null_default")]
    pub tarball_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseAsset {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub size: u64,
    #[serde(deserialize_with = "null_default")]
    pub download_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub browser_download_url: String,
    #[serde(deserialize_with = "null_default")]
    pub content_type: String,
    pub label: Option<String>,
    /// `sha256:` and the checksum. Files from before June 2025 have none.
    pub digest: Option<String>,
    /// `uploaded`, or `starter` for one that never arrived in full.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub tag_name: String,
    pub name: Option<String>,
    pub body: Option<String>,
    pub body_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub draft: bool,
    #[serde(deserialize_with = "null_default")]
    pub prerelease: bool,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    pub published_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub author: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub assets: Vec<ReleaseAsset>,
    #[serde(deserialize_with = "null_default")]
    pub target_commitish: String,
    /// Where its files go.
    #[serde(deserialize_with = "null_default")]
    pub upload_url: String,
    /// Locked: nobody can change it, its tag or its files.
    #[serde(deserialize_with = "null_default")]
    pub immutable: bool,
    pub discussion_url: Option<String>,
}

/// Language name to bytes of code.
pub type Languages = BTreeMap<String, u64>;

/// One person in `/repos/{repo}/contributors`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Contributor {
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub contributions: u64,
}

/// Full license details from `GET /licenses/{key}`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LicenseDetail {
    #[serde(deserialize_with = "null_default")]
    pub key: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub spdx_id: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub permissions: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub conditions: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MatchSpan {
    #[serde(deserialize_with = "null_default")]
    pub text: String,
    #[serde(deserialize_with = "null_default")]
    pub indices: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TextMatch {
    #[serde(deserialize_with = "null_default")]
    pub fragment: String,
    #[serde(deserialize_with = "null_default")]
    pub matches: Vec<MatchSpan>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeSearchItem {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub repository: Repository,
    #[serde(deserialize_with = "null_default")]
    pub text_matches: Vec<TextMatch>,
}

// GraphQL models: blame, branches, folder entry last commits

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlUser {
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlCommitAuthor {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
    pub user: Option<GqlUser>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlOid {
    #[serde(deserialize_with = "null_default")]
    pub oid: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlOidNodes {
    #[serde(deserialize_with = "null_default")]
    pub nodes: Vec<GqlOid>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BlameCommit {
    #[serde(deserialize_with = "null_default")]
    pub oid: String,
    #[serde(deserialize_with = "null_default")]
    pub abbreviated_oid: String,
    #[serde(deserialize_with = "null_default")]
    pub message_headline: String,
    #[serde(deserialize_with = "null_default")]
    pub committed_date: String,
    pub author: Option<GqlCommitAuthor>,
    #[serde(deserialize_with = "null_default")]
    pub parents: GqlOidNodes,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BlameRange {
    #[serde(deserialize_with = "null_default")]
    pub starting_line: usize,
    #[serde(deserialize_with = "null_default")]
    pub ending_line: usize,
    #[serde(deserialize_with = "null_default")]
    pub age: u32,
    #[serde(deserialize_with = "null_default")]
    pub commit: BlameCommit,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBlame {
    #[serde(deserialize_with = "null_default")]
    pub ranges: Vec<BlameRange>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBlameObject {
    pub blame: Option<GqlBlame>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBlameRepo {
    pub object: Option<GqlBlameObject>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBlameData {
    pub repository: Option<GqlBlameRepo>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlBranchCompare {
    #[serde(deserialize_with = "null_default")]
    pub ahead_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub behind_by: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlBranchPr {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub is_draft: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBranchPrNodes {
    #[serde(deserialize_with = "null_default")]
    pub nodes: Vec<GqlBranchPr>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlBranchTarget {
    #[serde(deserialize_with = "null_default")]
    pub oid: String,
    #[serde(deserialize_with = "null_default")]
    pub committed_date: String,
    #[serde(deserialize_with = "null_default")]
    pub message_headline: String,
    pub author: Option<GqlCommitAuthor>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlBranch {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub target: Option<GqlBranchTarget>,
    pub compare: Option<GqlBranchCompare>,
    #[serde(deserialize_with = "null_default")]
    pub associated_pull_requests: GqlBranchPrNodes,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBranchNodes {
    #[serde(deserialize_with = "null_default")]
    pub nodes: Vec<GqlBranch>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlRefName {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GqlBranchesRepo {
    pub default_branch_ref: Option<GqlRefName>,
    #[serde(deserialize_with = "null_default")]
    pub refs: GqlBranchNodes,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GqlBranchesData {
    pub repository: Option<GqlBranchesRepo>,
}

/// Last commit metadata for a single file or folder entry.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EntryCommit {
    #[serde(deserialize_with = "null_default")]
    pub oid: String,
    #[serde(deserialize_with = "null_default")]
    pub message_headline: String,
    #[serde(deserialize_with = "null_default")]
    pub committed_date: String,
    pub author: Option<GqlCommitAuthor>,
}

/// Extracts aliased `e0`, `e1`, ... commits from the folder commits GraphQL response.
pub fn parse_folder_commits(data: &serde_json::Value, count: usize) -> Vec<Option<EntryCommit>> {
    let Some(obj) = data.get("repository").and_then(|r| r.get("object")) else {
        return vec![None; count];
    };
    (0..count)
        .map(|i| {
            let node = obj.get(format!("e{i}"))?.get("nodes")?.get(0)?;
            serde_json::from_value::<EntryCommit>(node.clone()).ok()
        })
        .collect()
}

/// The number in the answer to the commit count query. `None` if the branch or tag isn't there.
pub fn parse_commit_count(data: &serde_json::Value) -> Option<u64> {
    data.pointer("/repository/object/history/totalCount")?.as_u64()
}

/// Extracts aliased `l0`, `l1`, ... symlink targets from the symlink targets GraphQL response.
pub fn parse_symlink_targets(data: &serde_json::Value, count: usize) -> Vec<Option<String>> {
    let Some(repo) = data.get("repository") else {
        return vec![None; count];
    };
    (0..count)
        .map(|i| {
            let text = repo.get(format!("l{i}"))?.get("text")?.as_str()?;
            let trimmed = text.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
        })
        .collect()
}

/// Signature verification details on a commit, including optional `signature` and `verified_at`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitVerification {
    #[serde(deserialize_with = "null_default")]
    pub verified: bool,
    #[serde(deserialize_with = "null_default")]
    pub reason: String,
    pub signature: Option<String>,
    pub verified_at: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CommitVerificationDetail {
    verification: Option<CommitVerification>,
}

/// Minimal view of a commit JSON payload used to read full verification fields from stored REST pages.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CommitVerificationRow {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    commit: CommitVerificationDetail,
}

impl CommitVerificationRow {
    pub fn into_verification(self) -> Option<CommitVerification> {
        self.commit.verification
    }
}

/// One page of the commits of a person.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CommitHistory {
    pub commits: Vec<CommitItem>,
    pub verifications: HashMap<String, CommitVerification>,
    /// Where the page after this one starts. `None` if this is the last one.
    pub next: Option<String>,
}

/// Reads the answer of the `CommitsOf` GraphQL query.
pub fn parse_commit_history(data: &serde_json::Value) -> CommitHistory {
    let history = &data["repository"]["object"]["history"];
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let mut out = CommitHistory::default();
    for node in history["nodes"].as_array().into_iter().flatten().filter(|node| node.is_object()) {
        let sha = text(&node["oid"]);
        let person = |role: &str, date: &str| {
            let git = &node[role];
            let user = &git["user"];
            let user = user.is_object().then(|| User {
                login: text(&user["login"]),
                avatar_url: text(&user["avatarUrl"]),
                ..User::default()
            });
            (user, GitActor { name: text(&git["name"]), email: text(&git["email"]), date: text(&node[date]) })
        };
        let (author, wrote) = person("author", "authoredDate");
        let (committer, committed) = person("committer", "committedDate");
        let signature = &node["signature"];
        if signature.is_object() {
            let verification = CommitVerification {
                verified: signature["isValid"].as_bool().unwrap_or_default(),
                reason: text(&signature["state"]).to_lowercase(),
                signature: None,
                verified_at: signature["verifiedAt"].as_str().map(str::to_string),
            };
            out.verifications.insert(sha.clone(), verification);
        }
        out.commits.push(CommitItem {
            sha,
            html_url: text(&node["url"]),
            author,
            committer,
            commit: CommitDetail {
                message: text(&node["message"]),
                author: Some(wrote),
                committer: Some(committed),
                ..CommitDetail::default()
            },
            parents: vec![],
        });
    }
    let page = &history["pageInfo"];
    out.next = page["endCursor"].as_str().filter(|_| page["hasNextPage"] == true).map(str::to_string);
    out
}

/// Summary of a commit's `statusCheckRollup` from GraphQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitChecks {
    pub state: CheckState,
    pub passed: u64,
    pub failed: u64,
    pub total: u64,
}

/// Extracts aliased `c0`, `c1`, ... commit check rollups from the `CommitChecks` GraphQL response.
/// Commits with null rollups or zero checks are omitted.
pub fn parse_commit_checks(data: &serde_json::Value, count: usize) -> HashMap<String, CommitChecks> {
    let Some(repo) = data.get("repository") else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for i in 0..count {
        let Some(node) = repo.get(format!("c{i}")).filter(|v| v.is_object()) else { continue };
        let Some(oid) = node.get("oid").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(rollup) = node.get("statusCheckRollup").filter(|v| v.is_object()) else { continue };
        let Some(state_str) = rollup.get("state").and_then(serde_json::Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let contexts = rollup.get("contexts").filter(|v| v.is_object());
        let total_count = contexts.and_then(|c| c.get("totalCount")).and_then(serde_json::Value::as_u64).unwrap_or(0);

        let (mut passed, mut failed, mut counted) = (0u64, 0u64, 0u64);
        if let Some(runs) = contexts.and_then(|c| c.get("checkRunCountsByState")).and_then(serde_json::Value::as_array)
        {
            for item in runs {
                let Some(n) = item.get("count").and_then(serde_json::Value::as_u64) else { continue };
                let st = item.get("state").and_then(serde_json::Value::as_str).unwrap_or("");
                counted += n;
                match st {
                    "SUCCESS" | "NEUTRAL" | "SKIPPED" => passed += n,
                    "FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" | "ERROR" => failed += n,
                    _ => {}
                }
            }
        }
        if let Some(statuses) =
            contexts.and_then(|c| c.get("statusContextCountsByState")).and_then(serde_json::Value::as_array)
        {
            for item in statuses {
                let Some(n) = item.get("count").and_then(serde_json::Value::as_u64) else { continue };
                let st = item.get("state").and_then(serde_json::Value::as_str).unwrap_or("");
                counted += n;
                match st {
                    "SUCCESS" => passed += n,
                    "FAILURE" | "ERROR" => failed += n,
                    _ => {}
                }
            }
        }
        let total = total_count.max(counted);
        if total == 0 {
            continue;
        }
        out.insert(oid.to_string(), CommitChecks { state: CheckState::of(state_str), passed, failed, total });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tree_and_contents() {
        let tree: GitTree = serde_json::from_str(
            r#"{"sha":"abc","truncated":false,"tree":[
                {"path":"src","mode":"040000","type":"tree","sha":"111"},
                {"path":"src/lib.rs","mode":"100644","type":"blob","sha":"222","size":420}
            ]}"#,
        )
        .unwrap();
        assert_eq!(tree.tree.len(), 2);
        assert_eq!(tree.tree[0].kind, "tree");
        assert_eq!(tree.tree[1].size, Some(420));

        let entry: ContentEntry = serde_json::from_str(
            r#"{"name":"README.md","path":"README.md","sha":"aaa","size":12,"type":"file","html_url":"https://github.com/o/r/blob/main/README.md"}"#,
        )
        .unwrap();
        assert_eq!(entry.kind, "file");
        assert_eq!(entry.name, "README.md");
    }

    #[test]
    fn parses_commit_compare_and_releases() {
        let commit: CommitFull = serde_json::from_str(
            r#"{"sha":"abc1234","commit":{"message":"Fix bug\n\nMore details"},"stats":{"total":5,"additions":3,"deletions":2},"files":[{"filename":"a.rs","status":"modified","additions":3,"deletions":2,"changes":5,"patch":"@@ -1 +1 @@\n-a\n+b"}]}"#,
        )
        .unwrap();
        assert_eq!(commit.title(), "Fix bug");
        assert_eq!(commit.description(), Some("More details"));
        assert_eq!(commit.files.len(), 1);

        let cmp: CompareResult = serde_json::from_str(
            r#"{"status":"ahead","ahead_by":2,"behind_by":1,"total_commits":2,"commits":[],"files":[]}"#,
        )
        .unwrap();
        assert_eq!(cmp.ahead_by, 2);
        assert_eq!(cmp.behind_by, 1);

        let rel: Release = serde_json::from_str(
            r#"{"id":7,"tag_name":"v1.0.0","name":"v1.0.0","prerelease":false,"assets":[{"id":1,"name":"app.dmg","size":2048,"browser_download_url":"https://example.com/app.dmg"}]}"#,
        )
        .unwrap();
        assert_eq!(rel.tag_name, "v1.0.0");
        assert_eq!(rel.assets[0].size, 2048);
    }

    #[test]
    fn parses_blame_branches_and_folder_commits() {
        let blame: GqlBlameData = serde_json::from_str(
            r#"{"repository":{"object":{"blame":{"ranges":[{"startingLine":1,"endingLine":10,"age":2,"commit":{"oid":"1234567890","abbreviatedOid":"1234567","messageHeadline":"Init","committedDate":"2026-01-01T00:00:00Z","parents":{"nodes":[{"oid":"0000000"}]}}}]}}}}"#,
        )
        .unwrap();
        let ranges = &blame.repository.unwrap().object.unwrap().blame.unwrap().ranges;
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0].ending_line, 10);
        assert_eq!(ranges[0].commit.parents.nodes[0].oid, "0000000");

        let branches: GqlBranchesData = serde_json::from_str(
            r#"{"repository":{"defaultBranchRef":{"name":"main"},"refs":{"nodes":[{"name":"feat","compare":{"aheadBy":3,"behindBy":1},"associatedPullRequests":{"nodes":[{"number":42,"title":"Add feat","state":"OPEN","isDraft":false}]}}]}}}"#,
        )
        .unwrap();
        let repo = branches.repository.unwrap();
        assert_eq!(repo.default_branch_ref.unwrap().name, "main");
        assert_eq!(repo.refs.nodes[0].compare.as_ref().unwrap().ahead_by, 3);
        assert_eq!(repo.refs.nodes[0].associated_pull_requests.nodes[0].number, 42);

        let val: serde_json::Value = serde_json::from_str(
            r#"{"repository":{"object":{"e0":{"nodes":[{"oid":"aaa","messageHeadline":"First","committedDate":"2026-01-01T00:00:00Z"}]},"e1":{"nodes":[]}}}}"#,
        )
        .unwrap();
        let entries = parse_folder_commits(&val, 2);
        assert_eq!(entries[0].as_ref().unwrap().message_headline, "First");
        assert!(entries[1].is_none());
    }

    #[test]
    fn parses_commit_count() {
        let found = serde_json::json!({"repository": {"object": {"history": {"totalCount": 12851}}}});
        assert_eq!(parse_commit_count(&found), Some(12851));
        let missing = serde_json::json!({"repository": {"object": null}});
        assert_eq!(parse_commit_count(&missing), None);
    }

    #[test]
    fn parses_symlink_targets() {
        let val = serde_json::json!({
            "repository": {
                "l0": {"text": "architecture.md\n"},
                "l1": null,
                "l2": {"text": ""}
            }
        });
        assert_eq!(parse_symlink_targets(&val, 3), vec![Some("architecture.md".into()), None, None]);
        assert_eq!(parse_symlink_targets(&serde_json::json!({}), 2), vec![None, None]);
    }

    #[test]
    fn parses_code_search_item() {
        let item: CodeSearchItem = serde_json::from_str(
            r#"{"name":"lib.rs","path":"src/lib.rs","sha":"abc","html_url":"https://github.com/o/r/blob/main/src/lib.rs","repository":{"full_name":"o/r"},"text_matches":[{"fragment":"fn main() {}","matches":[{"text":"main","indices":[3,7]}]}]}"#,
        )
        .unwrap();
        assert_eq!(item.path, "src/lib.rs");
        assert_eq!(item.text_matches[0].matches[0].indices, vec![3, 7]);
    }

    #[test]
    fn parses_commit_checks_with_nulls() {
        let val = serde_json::json!({
            "repository": {
                "c0": {
                    "oid": "aaaa",
                    "statusCheckRollup": {
                        "state": "FAILURE",
                        "contexts": {
                            "totalCount": 4,
                            "checkRunCountsByState": [
                                {"state": "SUCCESS", "count": 2},
                                {"state": "FAILURE", "count": 1},
                                null
                            ],
                            "statusContextCountsByState": [
                                {"state": "SUCCESS", "count": 1}
                            ]
                        }
                    }
                },
                "c1": {
                    "oid": "bbbb",
                    "statusCheckRollup": null
                },
                "c2": null,
                "c3": {
                    "oid": "cccc",
                    "statusCheckRollup": {
                        "state": "PENDING",
                        "contexts": {
                            "totalCount": 0,
                            "checkRunCountsByState": null,
                            "statusContextCountsByState": null
                        }
                    }
                },
                "c4": {
                    "oid": "dddd",
                    "statusCheckRollup": {
                        "state": "SUCCESS",
                        "contexts": {
                            "totalCount": 2,
                            "checkRunCountsByState": null,
                            "statusContextCountsByState": null
                        }
                    }
                }
            }
        });
        let parsed = parse_commit_checks(&val, 5);
        assert_eq!(
            parsed.get("aaaa"),
            Some(&CommitChecks { state: CheckState::Failed, passed: 3, failed: 1, total: 4 })
        );
        assert!(!parsed.contains_key("bbbb"));
        assert!(!parsed.contains_key("cccc"));
        assert_eq!(
            parsed.get("dddd"),
            Some(&CommitChecks { state: CheckState::Passed, passed: 0, failed: 0, total: 2 })
        );
        assert!(parse_commit_checks(&serde_json::json!({"repository": null}), 2).is_empty());
    }

    #[test]
    fn parses_commit_verification_fields() {
        let row: CommitVerificationRow = serde_json::from_str(
            r#"{"sha":"abc","commit":{"verification":{"verified":true,"reason":"valid","signature":"-----BEGIN SSH SIGNATURE-----\n...","verified_at":"2026-12-20T10:00:00Z"}}}"#,
        )
        .unwrap();
        let v = row.into_verification().unwrap();
        assert!(v.verified);
        assert_eq!(v.reason, "valid");
        assert!(v.signature.as_deref().unwrap().starts_with("-----BEGIN SSH"));
        assert_eq!(v.verified_at.as_deref(), Some("2026-12-20T10:00:00Z"));
    }
}
