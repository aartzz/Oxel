//! The rocket's releases: written, published, changed and deleted, with files that go up and down.
//! The bytes stay with the server, which hands this module only their size and checksum.

use serde_json::{Value, json};

use super::{DemoState, code::SHA_HEAD, data, pct_decode_lossy, to_html};

#[derive(Default)]
pub struct DemoReleases {
    /// Where this server is.
    pub base: String,
    /// Files that broke off once already.
    broken: Vec<String>,
    reactions: Vec<(u64, Value)>,
}

type Reply = Option<(u16, Value)>;

fn missing() -> Reply {
    Some((404, json!({ "message": "Not Found" })))
}

fn refuse(resource: &str, field: &str, code: &str) -> Reply {
    let error = json!({ "resource": resource, "field": field, "code": code });
    Some((422, json!({ "message": "Validation Failed", "errors": [error] })))
}

fn locked() -> Reply {
    Some((422, json!({ "message": "Cannot change an immutable release" })))
}

/// Puts the parts of a request into a release.
fn fill(release: &mut Value, body: &Value) {
    for key in ["tag_name", "target_commitish", "name", "prerelease", "draft"] {
        if !body[key].is_null() {
            release[key] = body[key].clone();
        }
    }
    if let Some(text) = body["body"].as_str() {
        release["body"] = json!(text);
        release["body_html"] = json!(to_html(text));
    }
    if release["draft"] == false && release["published_at"].is_null() {
        release["published_at"] = json!(data::now_iso());
        if let Some(category) = body["discussion_category_name"].as_str() {
            release["discussion_url"] = json!(format!("https://github.com/acme/rocket/discussions/90#{category}"));
        }
    }
    release["html_url"] = json!(format!(
        "https://github.com/acme/rocket/releases/tag/{}",
        release["tag_name"].as_str().unwrap_or_default()
    ));
}

fn sorted(list: &[Value]) -> Vec<Value> {
    let mut list = list.to_vec();
    // Drafts come first, as on GitHub.
    list.sort_by_key(|r| r["draft"] != true);
    list
}

pub fn handle(st: &mut DemoState, method: &str, segs: &[&str], query: &str, body: &str, user: &Value) -> Reply {
    let sent: Value = serde_json::from_str(body).unwrap_or_default();
    let (rest, uploads) = match segs {
        ["repos", "acme", "rocket", rest @ ..] => (rest, false),
        ["uploads", "repos", "acme", "rocket", rest @ ..] => (rest, true),
        _ => return None,
    };
    let base = st.new_releases.base.clone();
    let next = st.next_id();
    let list = &mut st.code.releases;
    for release in list.iter_mut().filter(|r| r["upload_url"].is_null()) {
        let to = format!("{base}/uploads/repos/acme/rocket/releases/{}/assets{{?name,label}}", release["id"]);
        release["upload_url"] = json!(to);
    }
    let at = |list: &[Value], id: &str| list.iter().position(|r| r["id"].as_u64() == id.parse().ok());
    let with_file = |list: &[Value], id: &str| {
        list.iter().position(|r| r["assets"].as_array().is_some_and(|a| at(a, id).is_some()))
    };
    match (method, rest) {
        ("GET", ["releases"]) => Some((200, json!(sorted(list)))),
        ("GET", ["releases", "latest"]) => {
            let latest = list.iter().find(|r| r["draft"] == false && r["prerelease"] == false);
            latest.map_or_else(missing, |r| Some((200, r.clone())))
        }
        ("GET", ["releases", id]) => at(list, id).map_or_else(missing, |i| Some((200, list[i].clone()))),
        ("GET", ["releases", "tags", tag @ ..]) => {
            let tag = pct_decode_lossy(&tag.join("/"));
            // Drafts can't be found by their tag.
            let found = list.iter().find(|r| r["tag_name"] == *tag && r["draft"] == false);
            found.map_or_else(missing, |r| Some((200, r.clone())))
        }
        ("POST", ["releases", "generate-notes"]) => {
            let (tag, since) = (sent["tag_name"].as_str()?, sent["previous_tag_name"].as_str().unwrap_or("v1.4.0"));
            let body = format!(
                "## What's Changed\n* Smooth the altitude readings by @ada-l in https://github.com/acme/rocket/pull/42\n\
                 \n**Full Changelog**: https://github.com/acme/rocket/compare/{since}...{tag}"
            );
            Some((200, json!({ "name": tag, "body": body })))
        }
        ("POST", ["releases"]) => {
            let tag = sent["tag_name"].as_str().unwrap_or_default().to_string();
            if list.iter().any(|r| r["tag_name"] == *tag && r["draft"] == false) {
                return refuse("Release", "tag_name", "already_exists");
            }
            let mut release = json!({
                "id": next, "target_commitish": "main", "name": null, "prerelease": false, "draft": false,
                "created_at": data::now_iso(), "published_at": null, "author": user, "assets": [], "immutable": false,
                "upload_url": format!("{base}/uploads/repos/acme/rocket/releases/{next}/assets{{?name,label}}"),
            });
            fill(&mut release, &sent);
            list.insert(0, release.clone());
            add_tag(st, &release);
            Some((201, release))
        }
        ("PATCH" | "DELETE", ["releases", "assets", id]) => {
            let Some(i) = with_file(list, id) else { return missing() };
            if list[i]["immutable"] == true {
                return locked();
            }
            let files = list[i]["assets"].as_array_mut()?;
            let at = at(files, id)?;
            if method == "DELETE" {
                files.remove(at);
                return Some((204, Value::Null));
            }
            if files.iter().any(|a| a["name"] == sent["name"]) {
                return refuse("ReleaseAsset", "name", "already_exists");
            }
            files[at]["name"] = sent["name"].clone();
            Some((200, files[at].clone()))
        }
        ("GET", ["releases", "assets", id]) => {
            let Some(i) = with_file(list, id) else { return missing() };
            let files = list[i]["assets"].as_array()?;
            let file = &files[at(files, id)?];
            let stash = file["stash"].as_u64().map_or_else(|| format!("made/{}", file["size"]), |n| n.to_string());
            Some((302, json!(format!("{base}/stash/{stash}"))))
        }
        ("GET", ["zipball" | "tarball", ..]) => Some((302, json!(format!("{base}/stash/made/300000")))),
        ("POST", ["releases", id, "assets"]) if uploads => {
            let Some(i) = at(list, id) else { return missing() };
            if list[i]["immutable"] == true {
                return locked();
            }
            let value = |key: &str| {
                let mut parts = query.split('&').filter_map(|p| p.split_once('='));
                parts.find(|(k, _)| *k == key).map(|(_, v)| pct_decode_lossy(v))
            };
            let name = value("name")?.replace([' ', '(', ')'], ".");
            let files = list[i]["assets"].as_array_mut()?;
            // Even half a file is in the way.
            if files.iter().any(|a| a["name"] == *name) {
                return refuse("ReleaseAsset", "name", "already_exists");
            }
            let mut file = json!({
                "id": next, "name": name, "label": value("label"), "state": "uploaded", "size": sent["size"],
                "digest": format!("sha256:{}", sent["sha256"].as_str()?), "stash": sent["stash"], "download_count": 0,
                "browser_download_url": format!("https://github.com/acme/rocket/releases/download/{name}"),
            });
            if name.contains("break") && !st.new_releases.broken.contains(&name) {
                st.new_releases.broken.push(name);
                file["state"] = json!("starter");
                files.push(file);
                return Some((502, json!({ "message": "Bad Gateway" })));
            }
            files.push(file.clone());
            // All of it is there, only the answer gets lost.
            if name.contains("lost") {
                return Some((502, json!({ "message": "Bad Gateway" })));
            }
            Some((201, file))
        }
        ("GET", ["releases", id, "reactions"]) => {
            let mine = st.new_releases.reactions.iter().filter(|(r, _)| r.to_string() == **id);
            Some((200, mine.map(|(_, reaction)| reaction.clone()).collect()))
        }
        ("POST", ["releases", id, "reactions"]) => {
            let reaction = json!({ "id": next, "content": sent["content"], "user": user });
            st.new_releases.reactions.push((id.parse().ok()?, reaction.clone()));
            Some((201, reaction))
        }
        ("DELETE", ["releases", _, "reactions", id]) => {
            st.new_releases.reactions.retain(|(_, r)| r["id"].as_u64() != id.parse().ok());
            Some((204, Value::Null))
        }
        ("PATCH", ["releases", id]) => {
            let Some(i) = at(list, id) else { return missing() };
            if list[i]["immutable"] == true {
                return locked();
            }
            fill(&mut list[i], &sent);
            let release = list[i].clone();
            add_tag(st, &release);
            Some((200, release))
        }
        ("DELETE", ["releases", id]) => {
            let Some(i) = at(list, id) else { return missing() };
            list.remove(i);
            Some((204, Value::Null))
        }
        ("POST", ["git", "tags"]) => Some((201, json!({ "sha": sent["object"], "tag": sent["tag"] }))),
        ("POST", ["git", "refs"]) => {
            let tag = sent["ref"].as_str()?.strip_prefix("refs/tags/")?;
            if st.code.tags.iter().any(|(name, _)| name == tag) {
                return Some((422, json!({ "message": "Reference already exists" })));
            }
            st.code.tags.insert(0, (tag.into(), sent["sha"].as_str()?.into()));
            Some((201, json!({ "ref": sent["ref"] })))
        }
        ("DELETE", ["git", "refs", "tags", tag @ ..]) => {
            let tag = pct_decode_lossy(&tag.join("/"));
            if list.iter().any(|r| r["tag_name"] == *tag && r["immutable"] == true) {
                return locked();
            }
            let before = st.code.tags.len();
            st.code.tags.retain(|(name, _)| *name != tag);
            if st.code.tags.len() == before {
                return Some((422, json!({ "message": "Reference does not exist" })));
            }
            Some((204, Value::Null))
        }
        _ => None,
    }
}

/// Publishing makes the tag, if there is none.
fn add_tag(st: &mut DemoState, release: &Value) {
    let tag = release["tag_name"].as_str().unwrap_or_default().to_string();
    if release["draft"] == false && !st.code.tags.iter().any(|(name, _)| *name == tag) {
        st.code.tags.insert(0, (tag, SHA_HEAD.into()));
    }
}
