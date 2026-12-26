//! Private README images. Build API paths locally, never send credentials to an image URL.
use github::{actions::WorkflowRuns, http::Client};

#[derive(Debug, PartialEq)]
pub(super) enum RepositoryImage {
    File(String),
    Badge(String),
}

fn component(value: &str) -> bool {
    !matches!(value, "" | "." | "..") && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub(super) fn repository_image(url: &str) -> Option<RepositoryImage> {
    let url = url.split('#').next()?;
    let (url, query) = url.split_once('?').unwrap_or((url, ""));
    let (path, raw) = match url.strip_prefix("https://raw.githubusercontent.com/") {
        Some(path) => (path, true),
        None => (url.strip_prefix("https://github.com/")?, false),
    };
    let (owner, rest) = path.split_once('/')?;
    let (repo, rest) = rest.split_once('/')?;
    if !component(owner) || !component(repo) {
        return None;
    }
    let base = format!("/repos/{owner}/{repo}");
    if !raw && let Some(workflow) = rest.strip_prefix("actions/workflows/").and_then(|p| p.strip_suffix("/badge.svg")) {
        if !component(workflow) {
            return None;
        }
        let mut api = format!("{base}/actions/workflows/{workflow}/runs?per_page=1");
        for pair in query.split('&').filter(|s| !s.is_empty()) {
            let (key, value) = pair.split_once('=')?;
            if !matches!(key, "branch" | "event")
                || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./%+".contains(&b))
            {
                return None;
            }
            api.push('&');
            api.push_str(pair);
        }
        return Some(RepositoryImage::Badge(api));
    }
    let file = if raw { rest } else { rest.strip_prefix("raw/").or_else(|| rest.strip_prefix("blob/"))? };
    let file = file.strip_prefix("refs/heads/").unwrap_or(file);
    let (rev, path) = file.split_once('/')?;
    if !component(rev) || !path.split('/').all(|part| component(&part.replace("%20", "_"))) {
        return None;
    }
    Some(RepositoryImage::File(format!("{base}/contents/{path}?ref={rev}")))
}

impl RepositoryImage {
    pub(super) fn fetch(&self, client: &Client) -> Option<Vec<u8>> {
        match self {
            Self::File(path) => {
                let mut bytes = Vec::new();
                client.download_file(path, &mut bytes, &|n| n <= super::MAX_BYTES).ok()?;
                Some(bytes)
            }
            Self::Badge(path) => {
                let runs: WorkflowRuns = client.get(path).ok()?;
                let run = runs.workflow_runs.first()?;
                Some(badge(&run.name, run.conclusion.as_deref().unwrap_or(&run.status)))
            }
        }
    }
}

fn badge(name: &str, status: &str) -> Vec<u8> {
    let (label, color) = match status {
        "success" => ("passing", "#1a7f37"),
        "failure" | "timed_out" => ("failing", "#cf222e"),
        "in_progress" => ("running", "#9a6700"),
        "queued" | "pending" | "waiting" | "requested" => ("pending", "#9a6700"),
        "cancelled" => ("cancelled", "#59636e"),
        "skipped" => ("skipped", "#59636e"),
        _ => ("unknown", "#59636e"),
    };
    let name: String = name.chars().take(64).collect();
    let mark = include_str!("mark.svg");
    let left = 26 + 7 * name.chars().count();
    let right = 12 + 6 * label.len();
    let width = left + right;
    let name = name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="20">
        <clipPath id="clip"><rect width="{width}" height="20" rx="3"/></clipPath>
        <g clip-path="url(#clip)">
        <rect width="{width}" height="20" fill="#424a53"/>
        <rect x="{left}" width="{right}" height="20" fill="{color}"/>
        {mark}
        <g fill="white" text-anchor="middle" font-family="Verdana,sans-serif" font-size="11">
        <text x="{}" y="14">{name}</text><text x="{}" y="14">{label}</text>
        </g></g></svg>"##,
        left / 2 + 8,
        left + right / 2
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readme_sources_use_repository_api_paths() {
        for url in [
            "https://github.com/o/r/raw/main/assets/icon.webp",
            "https://github.com/o/r/blob/main/assets/icon.webp?raw=true",
            "https://raw.githubusercontent.com/o/r/refs/heads/main/assets/icon.webp",
        ] {
            assert_eq!(
                repository_image(url),
                Some(RepositoryImage::File("/repos/o/r/contents/assets/icon.webp?ref=main".into()))
            );
        }
        assert_eq!(
            repository_image("https://github.com/o/r/actions/workflows/ci.yml/badge.svg?branch=main"),
            Some(RepositoryImage::Badge("/repos/o/r/actions/workflows/ci.yml/runs?per_page=1&branch=main".into()))
        );
    }

    #[test]
    fn never_turn_foreign_or_ambiguous_paths_into_api_calls() {
        for url in [
            "https://github.com.evil.example/o/r/raw/main/file",
            "https://github.com/o/r/raw/main/../secret",
            "https://github.com/o/r/raw/main/%2e%2e/secret",
            "https://github.com/o/r/actions/workflows/ci.yml/badge.svg?branch=main&per_page=100",
            "https://camo.githubusercontent.com/o/r/raw/main/file",
        ] {
            assert_eq!(repository_image(url), None);
        }
    }

    #[test]
    fn status_badge_escapes_workflow_names_and_renders() {
        let svg = badge("CI & <tests>", "failure");
        let text = std::str::from_utf8(&svg).unwrap();
        assert!(text.contains("CI &amp; &lt;tests&gt;"));
        assert!(text.contains(">failing<"));
        assert!(super::super::draw(&svg).is_some());
    }
    #[test]
    fn fallback_uses_account_and_requests_raw_contents() {
        use github::{
            auth::{AuthClient, Tokens},
            session::Session,
            vault::{MemoryVault, Vault},
        };
        use std::sync::Arc;
        let server = testkit::FakeGitHub::start();
        let token = server.add_user(1, "reader");
        let vault = Arc::new(MemoryVault::default());
        vault.save(1, &Tokens { access: token, refresh: None, expires_at: None, scopes: String::new() }).unwrap();
        let session = Arc::new(Session::new(1, AuthClient::new(&server.url()), vault, std::env::temp_dir()));
        let client = Client::with_base(session, &server.url());
        let file = "/repos/o/r/contents/icon.webp?ref=main";
        let runs = "/repos/o/r/actions/workflows/ci.yml/runs?per_page=1";
        server.set(file, serde_json::json!("image bytes"));
        server.set(runs, serde_json::json!({"workflow_runs":[{"name":"CI","conclusion":"success"}]}));
        RepositoryImage::File(file.into()).fetch(&client).unwrap();
        let svg = RepositoryImage::Badge(runs.into()).fetch(&client).unwrap();
        assert!(std::str::from_utf8(&svg).unwrap().contains(">passing<"));
        let requests = server.requests();
        assert_eq!(requests[0].accept.as_deref(), Some(github::http::RAW));
        assert!(requests.iter().all(|request| request.authorization.is_some()));
    }
}
