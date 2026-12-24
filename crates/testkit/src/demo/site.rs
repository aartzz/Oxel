//! Demo websites (Pages) and autolinks.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::settings::{check_admin, from_now_iso, validation_error};
use super::{DemoState, data::mins_ago};

#[derive(Default)]
pub struct DemoSites {
    sites: HashMap<String, Value>,
    builds: HashMap<String, Vec<Value>>,
    links: HashMap<String, Vec<Value>>,
    next: u64,
}

fn not_found() -> (u16, Value) {
    (404, json!({ "message": "Not Found" }))
}

pub fn handle(st: &mut DemoState, (method, segs, _, body): (&str, &[&str], &str, &str)) -> Option<(u16, Value)> {
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    if !matches!(rest, ["pages", ..] | ["autolinks", ..]) {
        return None;
    }
    let repo = format!("{owner}/{name}");
    if let Err(no) = check_admin(st, &repo) {
        return Some(no);
    }
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let sites = &mut st.sites;
    Some(match (method, rest) {
        ("GET", ["pages"]) => sites.sites.get(&repo).map_or_else(not_found, |site| (200, site.clone())),
        ("POST", ["pages"]) if sites.sites.contains_key(&repo) => {
            (409, json!({ "message": "GitHub Pages is already enabled." }))
        }
        ("POST", ["pages"]) => {
            let workflow = body["build_type"] == "workflow";
            if !workflow && body["source"]["branch"].as_str().is_none_or(str::is_empty) {
                return Some(validation_error("The source branch is missing"));
            }
            let source = if workflow { json!({ "branch": "main", "path": "/" }) } else { body["source"].clone() };
            let site = json!({
                "url": format!("https://api.github.com/repos/{repo}/pages"),
                "status": "built", "cname": null, "custom_404": false,
                "html_url": format!("https://{owner}.github.io/{name}/"),
                "build_type": if workflow { "workflow" } else { "legacy" },
                "source": source, "public": true, "https_enforced": true,
                "protected_domain_state": null, "pending_domain_unverified_at": null,
            });
            sites.sites.insert(repo.clone(), site.clone());
            let build = |status: &str, error: Value, commit: &str, ago: u64| {
                json!({
                    "status": status, "error": { "message": error }, "commit": commit, "duration": 2104,
                    "pusher": null, "created_at": mins_ago(ago), "updated_at": mins_ago(ago),
                })
            };
            let failed = json!("The tag `nav` in `_layouts/default.html` was not closed.");
            sites.builds.insert(
                repo,
                vec![
                    build("built", Value::Null, "351391cdcb88ffae71ec3028c91f375a8036a26b", 1),
                    build("errored", failed, "9f0c2ab4417f3a3d2d6a7b1c55f0a9e8d7c6b5a4", 90),
                ],
            );
            (201, site)
        }
        ("PUT", ["pages"]) => {
            let Some(site) = sites.sites.get_mut(&repo) else { return Some(not_found()) };
            if let Some(name) = body.get("cname") {
                if name.as_str().is_some_and(|name| name.starts_with("taken.")) {
                    return Some((
                        400,
                        json!({ "message": "The custom domain `taken.example.com` is already taken." }),
                    ));
                }
                site["cname"] = name.clone();
                site["https_enforced"] = json!(name.is_null());
                let host = name.as_str().map_or_else(|| format!("{owner}.github.io/{}", segs[2]), str::to_string);
                let scheme = if name.is_null() { "https" } else { "http" };
                site["html_url"] = json!(format!("{scheme}://{host}/"));
                site["https_certificate"] = match name.as_str() {
                    Some(host) => json!({
                        "state": "approved", "description": "Certificate is approved", "domains": [host],
                        "expires_at": from_now_iso(90 * 86_400),
                    }),
                    None => Value::Null,
                };
            }
            if let Some(on) = body.get("https_enforced") {
                site["https_enforced"] = on.clone();
            }
            for field in ["build_type", "source"] {
                if let Some(value) = body.get(field) {
                    site[field] = value.clone();
                }
            }
            (204, Value::Null)
        }
        ("DELETE", ["pages"]) => match sites.sites.remove(&repo) {
            Some(_) => (204, Value::Null),
            None => not_found(),
        },
        ("GET", ["pages", "builds"]) if sites.sites.contains_key(&repo) => (200, json!(sites.builds.get(&repo))),
        ("POST", ["pages", "builds"]) => {
            let Some(builds) = sites.builds.get_mut(&repo) else { return Some(not_found()) };
            let mut build = builds[0].clone();
            build["status"] = json!("queued");
            build["created_at"] = json!(mins_ago(0));
            builds.insert(0, build);
            (201, json!({ "status": "queued", "url": "" }))
        }
        ("GET", ["pages", "health"]) => {
            let host = sites.sites.get(&repo).and_then(|site| site["cname"].as_str());
            let Some(host) = host else { return Some(validation_error("There is no CNAME for this page")) };
            // Domains that start with "docs." lead here, others don't yet.
            let good = host.starts_with("docs.");
            let reason = if good { Value::Null } else { json!("Domain's DNS record could not be retrieved") };
            let domain = json!({
                "host": host, "uri": format!("http://{host}/"), "dns_resolves": good, "is_valid": good,
                "is_served_by_pages": good, "is_https_eligible": good, "reason": reason,
                "https_error": null, "caa_error": null,
            });
            (200, json!({ "domain": domain, "alt_domain": null }))
        }
        ("GET", ["autolinks"]) => (200, json!(sites.links(&repo))),
        ("POST", ["autolinks"]) => {
            let (prefix, url) = (body["key_prefix"].as_str(), body["url_template"].as_str());
            let (Some(prefix), Some(url)) = (prefix, url) else { return Some(validation_error("missing field")) };
            if !url.contains("<num>") {
                return Some(validation_error("url_template must contain <num>"));
            }
            if sites.links(&repo).iter().any(|link| link["key_prefix"] == prefix) {
                return Some(validation_error("key_prefix already exists"));
            }
            sites.next += 1;
            let link = json!({
                "id": 100 + sites.next, "key_prefix": prefix, "url_template": url,
                "is_alphanumeric": body["is_alphanumeric"].as_bool().unwrap_or(true),
            });
            sites.links(&repo).push(link.clone());
            (201, link)
        }
        ("DELETE", ["autolinks", id]) => {
            let links = sites.links(&repo);
            let before = links.len();
            links.retain(|link| link["id"].as_u64() != id.parse().ok());
            if links.len() == before { not_found() } else { (204, Value::Null) }
        }
        _ => return None,
    })
}

impl DemoSites {
    fn links(&mut self, repo: &str) -> &mut Vec<Value> {
        self.links.entry(repo.into()).or_insert_with(|| {
            vec![json!({
                "id": 1, "key_prefix": "TICKET-", "is_alphanumeric": false,
                "url_template": "https://tickets.example.com/browse?id=<num>",
            })]
        })
    }
}
