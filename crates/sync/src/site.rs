//! A repository's website (Pages) and its autolinks. Like webhooks they go straight to GitHub: what
//! publishes something shouldn't wait in the outbox and happen hours later.

use github::{
    ApiError, Client, Method,
    site::{Site, Source},
};
use serde_json::{Value, json};

use crate::{Want, code};

/// `null` as long as nothing is published.
pub fn site(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/pages"))
}

pub fn builds(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/pages/builds?per_page=5"))
}

/// GitHub looks the domain up when it's asked, and answers 202 until it knows. An error without a domain.
pub fn health(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/pages/health"))
}

pub fn autolinks(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/autolinks?per_page=100"))
}

/// Where the site comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    Workflow,
    Branch(Source),
}

impl From {
    fn put(&self, body: &mut Value) {
        match self {
            Self::Workflow => body["build_type"] = "workflow".into(),
            Self::Branch(source) => {
                body["build_type"] = "legacy".into();
                body["source"] = json!({ "branch": source.branch, "path": source.path });
            }
        }
    }
}

/// What can be changed about a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub from: From,
    pub domain: Option<String>,
    pub https: bool,
}

impl Setup {
    pub fn of(site: &Site) -> Self {
        let from = match (&site.build_type, &site.source) {
            (Some(kind), _) if kind == "workflow" => From::Workflow,
            (_, source) => From::Branch(source.clone().unwrap_or_default()),
        };
        Self { from, domain: site.cname.clone().filter(|name| !name.is_empty()), https: site.https_enforced }
    }

    /// Only what is different, so that nothing else is written over.
    fn body(&self, after: &Self) -> Value {
        let mut body = json!({});
        if self.from != after.from {
            after.from.put(&mut body);
        }
        if self.domain != after.domain {
            body["cname"] = json!(after.domain);
        }
        if self.https != after.https {
            body["https_enforced"] = after.https.into();
        }
        body
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SiteChange {
    Publish(From),
    Save {
        before: Setup,
        after: Setup,
    },
    /// Builds a site from a branch once more.
    Build,
    Unpublish,
    AddLink {
        prefix: String,
        url: String,
        letters: bool,
    },
    DropLink(u64),
}

impl SiteChange {
    pub(crate) fn send(&self, client: &Client, repo: &str) -> Result<(), ApiError> {
        let pages = format!("/repos/{repo}/pages");
        let (method, path, body) = match self {
            Self::Publish(from) => {
                let mut body = json!({});
                from.put(&mut body);
                (Method::POST, pages, Some(body))
            }
            Self::Save { before, after } => {
                if Setup::of(&client.get::<Site>(&pages)?) != *before {
                    let message = "somebody changed this site meanwhile, so nothing was saved".into();
                    return Err(ApiError::Status { status: 0, message });
                }
                (Method::PUT, pages, Some(before.body(after)))
            }
            Self::Build => (Method::POST, format!("{pages}/builds"), None),
            Self::Unpublish => (Method::DELETE, pages, None),
            Self::AddLink { prefix, url, letters } => {
                let body = json!({ "key_prefix": prefix, "url_template": url, "is_alphanumeric": letters });
                (Method::POST, format!("/repos/{repo}/autolinks"), Some(body))
            }
            Self::DropLink(id) => (Method::DELETE, format!("/repos/{repo}/autolinks/{id}"), None),
        };
        client.write(method, &path, body.as_ref()).map(|_| ())
    }

    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        match self {
            Self::AddLink { .. } | Self::DropLink(_) => vec![autolinks(repo)],
            Self::Publish(_) => vec![site(repo), builds(repo), code::repository(repo)],
            Self::Unpublish => vec![site(repo), code::repository(repo)],
            Self::Build => vec![site(repo), builds(repo)],
            Self::Save { before, after } => {
                let mut all = vec![site(repo)];
                all.extend((before.from != after.from).then(|| builds(repo)));
                all.extend((before.domain != after.domain && after.domain.is_some()).then(|| health(repo)));
                all
            }
        }
    }
}

/// What is wrong with a domain, before GitHub says it.
pub fn domain_trouble(typed: &str) -> Option<&'static str> {
    let name = typed.trim();
    if name.contains("://") || name.contains('/') {
        return Some("Only the name, such as www.example.com, without https:// and without a path.");
    }
    let lower = name.to_ascii_lowercase();
    if lower == "github.io" || lower.ends_with(".github.io") {
        return Some("Addresses under github.io are given by GitHub. Leave this empty for yours.");
    }
    let part = |part: &str| {
        let plain = part.chars().all(|c| c.is_alphanumeric() || c == '-');
        !part.is_empty() && part.len() <= 63 && plain && !part.starts_with('-') && !part.ends_with('-')
    };
    let whole = name.contains('.') && name.len() <= 253 && name.split('.').all(part);
    (!whole).then_some("This isn't a domain. It looks like www.example.com.")
}

/// What is wrong with an autolink, before GitHub says it.
pub fn link_trouble(prefix: &str, url: &str) -> Option<&'static str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-_+=:/#".contains(c);
    if !prefix.chars().all(plain) {
        return Some("The prefix can have letters, digits and . - _ + = : / #");
    }
    let web = url.starts_with("https://") || url.starts_with("http://");
    if !web || url.contains(char::is_whitespace) {
        return Some("The address starts with https:// and has no spaces.");
    }
    (!url.contains("<num>")).then_some("The address needs <num> where the number goes.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_sent() {
        let main = |path: &str| From::Branch(Source { branch: "main".into(), path: path.into() });
        let before = Setup { from: main("/"), domain: Some("a.example".into()), https: true };
        assert_eq!(before.body(&Setup { https: false, ..before.clone() }), json!({ "https_enforced": false }));
        assert_eq!(before.body(&Setup { domain: None, ..before.clone() }), json!({ "cname": null }));
        assert_eq!(before.body(&Setup { from: From::Workflow, ..before.clone() }), json!({ "build_type": "workflow" }));
        let docs = json!({ "build_type": "legacy", "source": { "branch": "main", "path": "/docs" } });
        assert_eq!(before.body(&Setup { from: main("/docs"), ..before.clone() }), docs);
    }

    #[test]
    fn domains_are_checked() {
        for good in ["example.com", "www.example.com", " docs.exämple.org "] {
            assert_eq!(domain_trouble(good), None, "{good}");
        }
        for bad in ["", "example", "https://example.com", "a.com/b", "a..b", "-a.com", "a b.com", "me.github.io"] {
            assert!(domain_trouble(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn autolinks_are_checked() {
        assert_eq!(link_trouble("TICKET-", "https://example.com/t?id=<num>"), None);
        assert!(link_trouble("TICK ET", "https://example.com/<num>").is_some());
        assert!(link_trouble("T-", "javascript:<num>").is_some());
        assert!(link_trouble("T-", "https://example.com/").is_some_and(|why| why.contains("<num>")));
    }
}
