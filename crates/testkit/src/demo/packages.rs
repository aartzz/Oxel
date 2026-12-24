//! Invented packages, including old images that no tag points at.
use super::{
    DemoState, Recorded,
    data::{ago, user},
    pct_decode_lossy, query_map,
};
use serde_json::{Value, json};
use std::sync::Mutex;

pub struct Entry {
    pub(super) package: Value,
    versions: Vec<Value>,
}

pub fn build() -> Vec<Entry> {
    let samples = [
        ("moonbase", "cli", "container", "cli/base", "public", 14),
        ("moonbase", "api", "maven", "dev.moonbase.api", "internal", 4),
        ("moonbase", "cli", "docker", "builder", "private", 3),
        ("mona-dev", "website", "npm", "orbit", "public", 96),
        ("mona-dev", "website", "rubygems", "moonlight", "private", 1),
        ("mona-dev", "", "nuget", "LightMeter", "public", 2),
    ];
    let mut entries = vec![];
    for (i, (owner, repo, kind, name, visibility, count)) in samples.into_iter().enumerate() {
        let login = if owner == "moonbase" {
            user(1001, owner, "Moonbase", "Organization")
        } else {
            user(1, owner, "Mona Dev", "User")
        };
        let path = name.replace('/', "%2F");
        let url = if repo.is_empty() {
            format!("https://github.com/users/{owner}/packages/{kind}/package/{path}")
        } else {
            format!("https://github.com/{owner}/{repo}/pkgs/{kind}/{path}")
        };
        let mut versions = vec![];
        for n in 0..count {
            let id = (i + 1) * 1000 + count - n;
            let step = if kind == "container" { 172800 } else { 3600 };
            let at = ago((3600 * (i + 1) + n * n * step) as u64);
            let version = format!("1.0.{}", count - n);
            let mut v = json!({
                "id": id, "name": version, "created_at": at, "updated_at": at,
                "html_url": format!("{url}/{id}"), "metadata": {"package_type": kind}
            });
            if kind == "container" {
                use sha2::{Digest, Sha256};
                let digest: String = Sha256::digest(version.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                v["name"] = json!(format!("sha256:{digest}"));
                let tags = match n {
                    0 => vec!["latest".to_owned(), version],
                    2 | 5 | 9 => vec![version],
                    _ => vec![],
                };
                v["metadata"]["container"] = json!({"tags": tags});
            }
            versions.push(v);
        }
        let repository = (!repo.is_empty()).then(|| json!({"full_name": format!("{owner}/{repo}")}));
        let package = json!({
            "id": i + 1, "owner": login, "name": name, "package_type": kind,
            "visibility": visibility, "repository": repository, "html_url": url,
            "version_count": count, "created_at": versions[count-1]["created_at"], "updated_at": versions[0]["updated_at"]
        });
        entries.push(Entry { package, versions });
    }
    entries
}

type Reply = (u16, Vec<(String, String)>, Value);

pub fn handle(state: &Mutex<DemoState>, rec: &Recorded) -> Option<Reply> {
    let (path, query) = rec.path.split_once('?').unwrap_or((&rec.path, ""));
    let parts: Vec<_> = path.trim_matches('/').split('/').collect();
    let (owner, rest, personal) = match parts.as_slice() {
        ["user", "packages", rest @ ..] => ("mona-dev", rest, false),
        ["users", login, "packages", rest @ ..] => (*login, rest, true),
        ["orgs", login, "packages", rest @ ..] => (*login, rest, false),
        _ => return None,
    };
    let mut st = state.lock().unwrap();
    st.user_for(rec.authorization.as_deref())?;
    if let Ok(scopes) = std::env::var("DEMO_SCOPES").or_else(|_| std::env::var("OXEL_FAKE_SCOPES"))
        && let Some(reply) = refusal(&rec.method, &scopes)
    {
        return Some(reply);
    }
    let (status, body) = answer(&mut st.packages, &rec.method, owner, rest, query, personal);
    Some((status, vec![], body))
}

fn refusal(method: &str, scopes: &str) -> Option<Reply> {
    let has = |scope: &str| scopes.split([',', ' ']).any(|s| s == scope);
    let (scope, action) = match method {
        _ if !has("read:packages") => ("read:packages", "list"),
        "DELETE" if !has("delete:packages") => ("delete:packages", "delete"),
        "POST" if !has("write:packages") => ("write:packages", "restore"),
        _ => return None,
    };
    Some((
        403,
        vec![("X-OAuth-Scopes".into(), scopes.into()), ("X-Accepted-OAuth-Scopes".into(), scope.into())],
        json!({"message": format!("You need at least {scope} scope to {action} packages.")}),
    ))
}

fn answer(
    entries: &mut [Entry],
    method: &str,
    owner: &str,
    path: &[&str],
    query: &str,
    personal: bool,
) -> (u16, Value) {
    let missing = (404, json!({"message":"Not Found"}));
    let query = query_map(query);
    let mut owned = entries
        .iter_mut()
        .filter(|e| e.package["owner"]["login"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(owner)));
    if path.is_empty() && method == "GET" {
        let Some(kind) = query.get("package_type") else { return (400, json!({"message":"package_type is required"})) };
        return (
            200,
            Value::Array(
                owned
                    .filter(|e| e.package["package_type"] == *kind && e.package["deleted_at"].is_null())
                    .map(|e| e.package.clone())
                    .collect(),
            ),
        );
    }
    let [kind, name, tail @ ..] = path else { return missing };
    let name = pct_decode_lossy(name);
    let Some(Entry { package, versions }) =
        owned.find(|e| e.package["package_type"] == *kind && e.package["name"] == name)
    else {
        return missing;
    };
    let restore = method == "POST" && tail.last() == Some(&"restore");
    if !package["deleted_at"].is_null() && !(restore && tail.len() == 1) {
        return missing;
    }
    let deleted = match query.get("state").map(String::as_str) {
        None | Some("active") => false,
        Some("deleted") => true,
        Some(_) => return (400, json!({"message":"state must be active or deleted"})),
    };
    match (method, tail) {
        ("GET", []) => return (200, package.clone()),
        ("GET", ["versions"]) if !deleted || !personal => {
            return (
                200,
                Value::Array(versions.iter().filter(|v| v["deleted_at"].is_null() != deleted).cloned().collect()),
            );
        }
        ("DELETE", []) | ("POST", ["restore"]) => {
            if package["deleted_at"].is_null() == restore {
                return missing;
            }
            package["deleted_at"] = if restore { Value::Null } else { json!(ago(0)) };
        }
        ("GET" | "DELETE", ["versions", id]) | ("POST", ["versions", id, "restore"]) => {
            let Some(v) = versions
                .iter_mut()
                .find(|v| v["id"].as_u64() == id.parse().ok() && v["deleted_at"].is_null() != restore)
            else {
                return missing;
            };
            if method == "GET" {
                return (200, v.clone());
            }
            let count = package["version_count"].as_u64().unwrap();
            if !restore && count == 1 {
                return (
                    400,
                    json!({"message":"You cannot delete the last version of a package. You must delete the package instead."}),
                );
            }
            if !restore && package["package_type"] == "npm" && v["name"] == "1.0.96" {
                return (
                    400,
                    json!({"message":"Publicly visible package versions with more than 5000 downloads cannot be deleted. Contact GitHub support for further assistance."}),
                );
            }
            v["deleted_at"] = if restore { Value::Null } else { json!(ago(0)) };
            package["version_count"] = json!(if restore { count + 1 } else { count - 1 });
        }
        _ => return missing,
    }
    (204, Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_refusal_names_the_missing_permission() {
        for method in ["GET", "DELETE", "POST"] {
            let (status, headers, body) = refusal(method, "repo").unwrap();
            assert_eq!(status, 403);
            assert_eq!(headers[1].1, "read:packages");
            assert_eq!(body["message"], "You need at least read:packages scope to list packages.");
            assert!(refusal(method, "read:packages, write:packages, delete:packages").is_none());
        }
        assert_eq!(refusal("DELETE", "read:packages").unwrap().1[1].1, "delete:packages");
        assert_eq!(refusal("POST", "read:packages").unwrap().1[1].1, "write:packages");
    }

    #[test]
    fn lists_need_a_kind_and_only_the_owner_can_see_deleted_versions() {
        let mut entries = build();
        assert_eq!(answer(&mut entries, "GET", "mona-dev", &[], "", true).0, 400);
        let list = answer(&mut entries, "GET", "mona-dev", &[], "package_type=npm", true);
        assert_eq!(list.1[0]["name"], "orbit");
        assert_eq!(
            answer(&mut entries, "GET", "mona-dev", &["npm", "orbit", "versions"], "state=deleted", true).0,
            404
        );
    }

    #[test]
    fn an_image_can_be_deleted_and_brought_back() {
        let mut entries = build();
        let mut request = |method, path: &str, q| {
            answer(&mut entries, method, "moonbase", &path.split('/').collect::<Vec<_>>(), q, false)
        };
        let path = "container/cli%2Fbase/versions";
        let versions = request("GET", path, "").1;
        assert_eq!(versions.as_array().unwrap().len(), 14);
        let one = format!("{path}/{}", versions[0]["id"]);
        assert_eq!(request("DELETE", &one, "").0, 204);
        assert_eq!(request("GET", &one, "").0, 404);
        assert!(request("GET", path, "state=deleted").1[0]["deleted_at"].is_string());
        assert_eq!(request("POST", &format!("{one}/restore"), "").0, 204);
        assert_eq!(request("POST", &format!("{one}/restore"), "").0, 404);
    }
    #[test]
    fn the_last_version_and_a_popular_release_are_protected() {
        let mut entries = build();
        for e in &mut entries {
            if e.package["package_type"] != "npm" && e.package["package_type"] != "rubygems" {
                continue;
            }
            let kind = e.package["package_type"].as_str().unwrap().to_owned();
            let name = e.package["name"].as_str().unwrap().to_owned();
            let id = e.versions[0]["id"].to_string();
            let mut call =
                |method, path: &[&str]| answer(std::slice::from_mut(e), method, "mona-dev", path, "", false).0;
            assert_eq!(call("DELETE", &[&kind, &name, "versions", &id]), 400);
            assert_eq!(call("DELETE", &[&kind, &name]), 204);
            assert_eq!(call("GET", &[&kind, &name]), 404);
            assert_eq!(call("POST", &[&kind, &name, "restore"]), 204);
        }
    }
}
