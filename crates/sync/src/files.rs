//! What a page needs to change a file on GitHub: its text, where its branch is, and what the user may do.

use serde::Deserialize;
use serde_json::json;

use crate::{Want, code::MAX_BLOB_BYTES};

const EDIT: &str = "\
query EditFile($owner: String!, $name: String!, $ref: String!, $file: String!, $folder: String!) {
  viewer { login }
  repository(owner: $owner, name: $name) {
    viewerPermission
    isArchived
    defaultBranchRef { name }
    ref(qualifiedName: $ref) {
      name
      target { oid }
      refUpdateRule { viewerCanPush requiredApprovingReviewCount }
      rules(first: 50) { nodes { type } }
    }
    file: object(expression: $file) {
      __typename
      ... on Blob { oid isBinary isTruncated byteSize text }
    }
    folder: object(expression: $folder) { ... on Tree { entries { name type mode } } }
  }
}";

/// `path` is empty for a new file. Its folder's names come along, to see whether a name is taken.
pub fn editing_in(repo: &str, branch: &str, path: &str, folder: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let variables = json!({
        "owner": owner, "name": name, "ref": format!("refs/heads/{branch}"),
        "file": format!("{branch}:{path}"), "folder": format!("{branch}:{folder}"),
    });
    Want::Graph { name: "EditFile".into(), query: EDIT.into(), variables: variables.to_string() }
}

pub fn editing(repo: &str, branch: &str, path: &str) -> Want {
    editing_in(repo, branch, path, path.rsplit_once('/').map_or("", |(folder, _)| folder))
}

/// How GitHub shows text that isn't saved yet.
pub fn preview(repo: &str, text: &str) -> Want {
    Want::Markdown { repo: repo.into(), text: text.into() }
}

/// The answer to `editing`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Editing {
    viewer: Viewer,
    repository: Option<Place>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Viewer {
    login: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Place {
    viewer_permission: Option<String>,
    is_archived: bool,
    default_branch_ref: Option<Named>,
    #[serde(rename = "ref")]
    branch: Option<Branch>,
    file: Option<Blob>,
    folder: Option<Folder>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Branch {
    target: Target,
    ref_update_rule: Option<UpdateRule>,
    rules: Option<Rules>,
}

#[derive(Debug, Clone, Deserialize)]
struct Target {
    oid: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateRule {
    viewer_can_push: bool,
    required_approving_review_count: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
struct Rules {
    nodes: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Blob {
    #[serde(rename = "__typename")]
    kind: String,
    oid: String,
    is_binary: Option<bool>,
    is_truncated: bool,
    byte_size: usize,
    text: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Folder {
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize)]
struct Entry {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    mode: u32,
}

/// What is at the path, and whether it can be edited as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found<'a> {
    Nothing,
    Folder,
    Text(&'a str),
    Binary,
    /// Text, but not in UTF-8. Saving it would change letters nobody touched.
    OtherEncoding,
    TooLarge,
    /// Only a note where the real file is.
    Lfs,
}

impl Editing {
    fn place(&self) -> Option<&Place> {
        self.repository.as_ref()
    }

    pub fn login(&self) -> &str {
        &self.viewer.login
    }

    pub fn default_branch(&self) -> Option<&str> {
        Some(&self.place()?.default_branch_ref.as_ref()?.name)
    }

    /// The branch's last commit. `None` if it isn't a branch, but a tag or a commit.
    pub fn head(&self) -> Option<&str> {
        Some(&self.place()?.branch.as_ref()?.target.oid)
    }

    pub fn is_archived(&self) -> bool {
        self.place().is_some_and(|p| p.is_archived)
    }

    /// Whether the user may push to the repository at all. If not, a fork is the way.
    pub fn can_push(&self) -> bool {
        let may = self.place().and_then(|p| p.viewer_permission.as_deref());
        matches!(may, Some("ADMIN" | "MAINTAIN" | "WRITE"))
    }

    /// The branch takes changes only through a pull request, or from others.
    pub fn is_protected(&self) -> bool {
        let Some(branch) = self.place().and_then(|p| p.branch.as_ref()) else { return false };
        let old = branch.ref_update_rule.as_ref();
        let rules = branch.rules.iter().flat_map(|r| &r.nodes);
        old.is_some_and(|r| !r.viewer_can_push || r.required_approving_review_count.is_some_and(|n| n > 0))
            || rules.into_iter().any(|r| matches!(&*r.kind, "PULL_REQUEST" | "UPDATE" | "REQUIRED_STATUS_CHECKS"))
    }

    /// Which version of the file this is.
    pub fn version(&self) -> &str {
        self.place().and_then(|p| p.file.as_ref()).map_or("", |f| &f.oid)
    }

    pub fn found(&self) -> Found<'_> {
        let Some(file) = self.place().and_then(|p| p.file.as_ref()) else { return Found::Nothing };
        match &file.text {
            _ if file.kind != "Blob" => Found::Folder,
            _ if file.byte_size > MAX_BLOB_BYTES || file.is_truncated => Found::TooLarge,
            None => Found::Binary,
            Some(_) if file.is_binary == Some(true) => Found::Binary,
            Some(text) if text.starts_with("version https://git-lfs.github.com/spec/") => Found::Lfs,
            // GitHub puts a sign in place of what it can't read.
            Some(text) if text.len() != file.byte_size => Found::OtherEncoding,
            Some(text) => Found::Text(text),
        }
    }

    /// Whether the folder has something by this name.
    pub fn is_taken(&self, name: &str) -> bool {
        self.entries().iter().any(|e| e.name == name)
    }

    fn entries(&self) -> &[Entry] {
        self.place().and_then(|p| p.folder.as_ref()).map_or(&[], |f| &f.entries)
    }

    /// Git's mode of a file in the folder, such as `100755` for a program.
    pub fn mode(&self, name: &str) -> Option<String> {
        let entry = self.entries().iter().find(|e| e.name == name && e.kind == "blob")?;
        Some(format!("{:o}", entry.mode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(edit: impl FnOnce(&mut serde_json::Value)) -> Editing {
        let mut doc = json!({
            "viewer": { "login": "ana" },
            "repository": {
                "viewerPermission": "WRITE", "isArchived": false, "defaultBranchRef": { "name": "main" },
                "ref": { "name": "main", "target": { "oid": "head" }, "refUpdateRule": null, "rules": { "nodes": [] } },
                "file": { "__typename": "Blob", "oid": "v1", "isBinary": false, "isTruncated": false, "byteSize": 3, "text": "hi\n" },
                "folder": { "entries": [{ "name": "run.sh", "type": "blob", "mode": 33261 }, { "name": "src", "type": "tree", "mode": 16384 }] },
            },
        });
        edit(&mut doc["repository"]);
        serde_json::from_value(doc).unwrap()
    }

    #[test]
    fn says_what_can_be_edited() {
        let found = |edit: fn(&mut serde_json::Value)| format!("{:?}", answer(edit).found());
        assert_eq!(answer(|_| {}).found(), Found::Text("hi\n"));
        assert_eq!(found(|r| r["file"] = json!(null)), "Nothing");
        assert_eq!(found(|r| r["file"] = json!({ "__typename": "Tree" })), "Folder");
        assert_eq!(found(|r| r["file"]["text"] = json!(null)), "Binary");
        assert_eq!(found(|r| r["file"]["byteSize"] = json!(2)), "OtherEncoding");
        assert_eq!(found(|r| r["file"]["byteSize"] = json!(2_000_000)), "TooLarge");
        let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:1\n";
        assert_eq!(answer(|r| r["file"]["text"] = json!(pointer)).found(), Found::Lfs);
    }

    #[test]
    fn rights_and_rules() {
        let open = answer(|_| {});
        assert!(open.can_push() && !open.is_protected());
        assert!(!answer(|r| r["viewerPermission"] = json!("READ")).can_push());
        assert!(answer(|r| r["ref"]["rules"]["nodes"] = json!([{ "type": "PULL_REQUEST" }])).is_protected());
        // This one only adds a review.
        assert!(!answer(|r| r["ref"]["rules"]["nodes"] = json!([{ "type": "COPILOT_CODE_REVIEW" }])).is_protected());
        let rule = json!({ "viewerCanPush": true, "requiredApprovingReviewCount": 1 });
        assert!(answer(|r| r["ref"]["refUpdateRule"] = rule).is_protected());
        assert_eq!(answer(|r| r["ref"] = json!(null)).head(), None);
        assert_eq!((open.mode("run.sh").as_deref(), open.mode("src")), (Some("100755"), None));
        assert!(open.is_taken("src") && !open.is_taken("new.txt"));
    }
}
