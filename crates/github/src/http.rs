//! One HTTP client for the REST and GraphQL APIs: conditional requests, rate limits, clear errors.

use std::{
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::de::DeserializeOwned;
use ureq::{
    config::RedirectAuthHeaders,
    http::{HeaderMap, Method, Request, Response},
};

use crate::{auth::now, session::Session};

pub const API: &str = "https://api.github.com";
/// Adds `body_html` next to `body`, which is what the app draws.
pub const FULL: &str = "application/vnd.github.full+json";
pub const JSON: &str = "application/vnd.github+json";
pub const HTML: &str = "application/vnd.github.html+json";
pub const RAW: &str = "application/vnd.github.raw+json";
pub const TEXT_MATCH: &str = "application/vnd.github.text-match+json";

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// No answer at all: offline, timed out, or the connection broke.
    #[error("could not reach GitHub")]
    Offline(#[source] Box<ureq::Error>),
    #[error("you are signed out of this account")]
    SignedOut,
    #[error("GitHub's rate limit is used up")]
    RateLimited { until: u64 },
    /// The organization blocks apps it hasn't approved.
    #[error("{0}")]
    AppBlocked(String),
    /// The organization needs a single sign-on session. The link starts one.
    #[error("this organization needs single sign-on: {}", url.as_deref().unwrap_or_default())]
    NeedsSso { url: Option<String> },
    /// The token lacks an OAuth scope that this query or change requires.
    #[error("sign in again to grant the needed permission: {0}")]
    NeedsScope(String),
    #[error("Oxel is in read-only mode, so nothing was sent")]
    ReadOnly,
    #[error("not found, or you have no access")]
    NotFound,
    /// GitHub works in the background on something this needs, such as a fork.
    #[error("GitHub isn't done yet: {0}")]
    NotReady(String),
    #[error("GitHub answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("could not write the file: {0}")]
    Disk(#[source] std::io::Error),
    #[error("GitHub sent something unexpected: {0}")]
    Decode(#[from] serde_json::Error),
    #[error(transparent)]
    Session(#[from] crate::session::SessionError),
}

impl ApiError {
    /// GitHub may have acted on the request, even though it didn't say so.
    pub fn may_have_arrived(&self) -> bool {
        use std::io::ErrorKind::{ConnectionRefused, HostUnreachable, NetworkUnreachable};
        match self {
            Self::Offline(e) => match &**e {
                ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Tls(_) => false,
                ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => false,
                ureq::Error::Io(e) => !matches!(e.kind(), ConnectionRefused | HostUnreachable | NetworkUnreachable),
                _ => true,
            },
            Self::Status { status, .. } => *status >= 500,
            _ => false,
        }
    }

    /// Worth trying again later without anything else changing.
    pub fn is_temporary(&self) -> bool {
        match self {
            Self::Offline(_) | Self::RateLimited { .. } | Self::NotReady(_) => true,
            Self::Status { status, .. } => *status >= 500,
            Self::Session(e) => e.is_temporary(),
            _ => false,
        }
    }
}

/// What GitHub last said about one of its request budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub limit: u32,
    pub remaining: u32,
    pub reset: u64,
}

impl Budget {
    const FULL: Self = Self { limit: 5000, remaining: 5000, reset: 0 };

    /// The budget now, counting a reset that has passed.
    pub fn current(self) -> Self {
        if self.reset <= now() { Self { remaining: self.limit, ..self } } else { self }
    }

    /// Background work stops at half, so clicks always have room.
    pub fn allows_background(self) -> bool {
        let b = self.current();
        b.remaining > b.limit / 2
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Budgets {
    pub rest: Budget,
    pub graphql: Budget,
    pub search: Budget,
}

/// What a conditional request came back with.
#[derive(Debug)]
pub enum Fetched {
    Unchanged { poll_after: Option<Duration> },
    New(Page),
}

#[derive(Debug)]
pub struct Page {
    pub body: String,
    pub etag: Option<String>,
    /// The `rel="next"` link, as a path.
    pub next: Option<String>,
    pub poll_after: Option<Duration>,
}

impl Page {
    pub fn parse<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        Ok(serde_json::from_str(&self.body)?)
    }
}

/// Talks to GitHub as one account. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    base: Arc<str>,
    session: Arc<Session>,
    budgets: Arc<Mutex<Budgets>>,
    read_only: bool,
}

/// How long a log or a download may take.
const LONG: Duration = Duration::from_secs(15 * 60);

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: String,
}

impl Client {
    pub fn new(session: Arc<Session>) -> Self {
        Self::with_base(session, API)
    }

    pub fn with_base(session: Arc<Session>, base: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            // Renamed repositories redirect inside the API and need the token again. Logs and
            // downloads redirect to storage elsewhere, which must never see it.
            .redirect_auth_headers(RedirectAuthHeaders::SameHost)
            .user_agent("Oxel")
            .build()
            .into();
        Self {
            agent,
            base: base.trim_end_matches('/').into(),
            session,
            budgets: Arc::new(Mutex::new(Budgets {
                rest: Budget::FULL,
                graphql: Budget::FULL,
                search: Budget { limit: 30, remaining: 30, reset: 0 },
            })),
            read_only: false,
        }
    }

    /// Refuses every change to GitHub. For trying things out with a real account.
    pub fn read_only(mut self, on: bool) -> Self {
        self.read_only = on;
        self
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    fn check_writable(&self) -> Result<(), ApiError> {
        if self.read_only { Err(ApiError::ReadOnly) } else { Ok(()) }
    }

    pub fn budgets(&self) -> Budgets {
        *self.budgets.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn once(
        &self,
        method: &Method,
        path: &str,
        accept: &str,
        etag: Option<&str>,
        body: Option<&str>,
        token: &str,
    ) -> Result<Reply, ApiError> {
        let mut reply = self.open(method, path, accept, etag, body, token, None)?;
        let body = reply.body_mut().with_config().limit(64 << 20).read_to_string().map_err(offline)?;
        Ok(Reply { status: reply.status().as_u16(), headers: reply.headers().clone(), body })
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        &self,
        method: &Method,
        path: &str,
        accept: &str,
        etag: Option<&str>,
        body: Option<&str>,
        token: &str,
        patience: Option<Duration>,
    ) -> Result<Response<ureq::Body>, ApiError> {
        let url = if path.starts_with("http") { path.to_string() } else { format!("{}{path}", self.base) };
        // Never send the token anywhere but GitHub, whatever a response links to.
        if !url.strip_prefix(&*self.base).is_some_and(|rest| rest.starts_with(['/', '?'])) {
            return Err(ApiError::Status {
                status: 0,
                message: "refused to send credentials to another server".into(),
            });
        }
        let mut request = Request::builder()
            .method(method)
            .uri(url)
            .header("Accept", accept)
            .header("Authorization", format!("Bearer {token}"))
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        let reply = match body {
            Some(body) => {
                let request = request.header("Content-Type", "application/json").body(body.to_string());
                self.agent.run(request.map_err(|e| offline(e.into()))?)
            }
            None => {
                let request = request.body(()).map_err(|e| offline(e.into()))?;
                match patience {
                    Some(time) => {
                        self.agent.run(self.agent.configure_request(request).timeout_global(Some(time)).build())
                    }
                    None => self.agent.run(request),
                }
            }
        }
        .map_err(offline)?;
        self.note_budget(reply.headers());
        Ok(reply)
    }

    /// Reads a long answer piece by piece. Meant for files, which GitHub keeps on other servers.
    fn stream(&self, path: &str, mut each: impl FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError> {
        let mut token = self.session.token()?;
        let mut reply = self.open(&Method::GET, path, JSON, None, None, &token, Some(LONG))?;
        if reply.status() == 401 {
            token = self.session.renew_if_still(&token)?;
            reply = self.open(&Method::GET, path, JSON, None, None, &token, Some(LONG))?;
        }
        let status = reply.status().as_u16();
        if !(200..300).contains(&status) {
            let body = reply.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
            return Err(classify(&Reply { status, headers: reply.headers().clone(), body }));
        }
        let mut body = reply.into_body().into_with_config().limit(u64::MAX).reader();
        let mut piece = vec![0; 64 << 10];
        loop {
            match body.read(&mut piece).map_err(|e| offline(e.into()))? {
                0 => return Ok(()),
                n => each(&piece[..n]).map_err(ApiError::Disk)?,
            }
        }
    }

    /// Text such as a log. Of a very long one only the last `keep` bytes, from the start of a
    /// line; the second value tells whether something is missing.
    pub fn tail(&self, path: &str, keep: usize) -> Result<(String, bool), ApiError> {
        let (mut text, mut cut) = (Vec::new(), false);
        self.stream(path, |piece| {
            text.extend_from_slice(piece);
            if text.len() > keep * 2 {
                text.drain(..text.len() - keep);
                cut = true;
            }
            Ok(())
        })?;
        if text.len() > keep {
            text.drain(..text.len() - keep);
            cut = true;
        }
        if cut && let Some(end) = text.iter().position(|b| *b == b'\n') {
            text.drain(..=end);
        }
        Ok((String::from_utf8_lossy(&text).into_owned(), cut))
    }

    /// Saves a file. A download that breaks off leaves nothing behind.
    pub fn download(&self, path: &str, to: &std::path::Path) -> Result<(), ApiError> {
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let part = std::path::PathBuf::from(part);
        let mut file = std::fs::File::create(&part).map_err(ApiError::Disk)?;
        let result = self
            .stream(path, |piece| std::io::Write::write_all(&mut file, piece))
            .and_then(|()| std::fs::rename(&part, to).map_err(ApiError::Disk));
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result
    }

    /// Sends a request, renewing the token once if GitHub says it's no longer good.
    fn send(
        &self,
        method: Method,
        path: &str,
        accept: &str,
        etag: Option<&str>,
        body: Option<&str>,
    ) -> Result<Reply, ApiError> {
        let token = self.session.token()?;
        let mut reply = self.once(&method, path, accept, etag, body, &token)?;
        if reply.status == 401 {
            let token = self.session.renew_if_still(&token)?;
            reply = self.once(&method, path, accept, etag, body, &token)?;
        }
        match reply.status {
            200..=299 | 304 => Ok(reply),
            _ => Err(classify(&reply)),
        }
    }

    fn note_budget(&self, headers: &HeaderMap) {
        let number = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
        let (Some(limit), Some(remaining), Some(reset)) =
            (number("x-ratelimit-limit"), number("x-ratelimit-remaining"), number("x-ratelimit-reset"))
        else {
            return;
        };
        let budget = Budget { limit: limit as u32, remaining: remaining as u32, reset };
        let mut budgets = self.budgets.lock().unwrap_or_else(|e| e.into_inner());
        match headers.get("x-ratelimit-resource").and_then(|v| v.to_str().ok()) {
            Some("graphql") => budgets.graphql = budget,
            Some("search") => budgets.search = budget,
            Some("core") | None => budgets.rest = budget,
            Some(_) => {}
        }
    }

    /// GET, skipping the download when nothing changed. A 304 costs nothing.
    pub fn fetch(&self, path: &str, accept: &str, etag: Option<&str>) -> Result<Fetched, ApiError> {
        let reply = self.send(Method::GET, path, accept, etag, None)?;
        let header = |name: &str| reply.headers.get(name).and_then(|v| v.to_str().ok());
        let poll_after = header("x-poll-interval").and_then(|v| v.parse().ok()).map(Duration::from_secs);
        if reply.status == 304 {
            return Ok(Fetched::Unchanged { poll_after });
        }
        Ok(Fetched::New(Page {
            etag: header("etag").map(str::to_string),
            next: header("link").and_then(next_link),
            poll_after,
            body: reply.body,
        }))
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        Ok(serde_json::from_str(&self.send(Method::GET, path, FULL, None, None)?.body)?)
    }

    /// A change on GitHub. Returns the body, which may be empty.
    pub fn write(&self, method: Method, path: &str, body: Option<&serde_json::Value>) -> Result<String, ApiError> {
        self.check_writable()?;
        let body = body.map(|b| b.to_string());
        Ok(self.send(method, path, FULL, None, body.as_deref())?.body)
    }

    /// Markdown as GitHub shows it in a file of `repo`. Changes nothing, so it works read-only too.
    pub fn markdown(&self, text: &str, repo: &str) -> Result<String, ApiError> {
        let body = serde_json::json!({ "text": text, "mode": "markdown", "context": repo }).to_string();
        Ok(self.send(Method::POST, "/markdown", HTML, None, Some(&body))?.body)
    }

    /// Runs a query. An error in the answer fails the whole call, unless it is about one entry of a list.
    pub fn graphql<T: DeserializeOwned>(&self, query: &str, variables: serde_json::Value) -> Result<T, ApiError> {
        let (data, error) = self.graphql_partial(query, variables)?;
        match error {
            Some(e) => Err(e),
            None => Ok(serde_json::from_value(data)?),
        }
    }

    /// Runs a query and keeps the parts that worked. The error is the first one GitHub reported.
    pub fn graphql_partial(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<(serde_json::Value, Option<ApiError>), ApiError> {
        if query.trim_start().starts_with("mutation") {
            self.check_writable()?;
        }
        let body = serde_json::json!({ "query": query, "variables": variables }).to_string();
        let reply = self.send(Method::POST, "/graphql", JSON, None, Some(&body))?;
        let mut answer: serde_json::Value = serde_json::from_str(&reply.body)?;
        let mut errors = answer["errors"].as_array().into_iter().flatten();
        let error = errors.find(|e| !is_in_a_list(e)).map(|e| match e["type"].as_str() {
            Some("RATE_LIMITED") => ApiError::RateLimited { until: self.budgets().graphql.reset.max(now() + 60) },
            Some("NOT_FOUND") => ApiError::NotFound,
            Some("INSUFFICIENT_SCOPES") => {
                ApiError::NeedsScope(e["message"].as_str().unwrap_or("missing required OAuth scope").to_string())
            }
            _ => match e["message"].as_str().unwrap_or("no explanation").to_string() {
                message if message.contains("OAuth App access restrictions") => ApiError::AppBlocked(message),
                message if message.contains("SAML enforcement") => ApiError::NeedsSso { url: None },
                message => ApiError::Status { status: reply.status, message },
            },
        });
        match error {
            Some(e @ ApiError::RateLimited { .. }) => Err(e),
            error => Ok((answer["data"].take(), error)),
        }
    }
}

/// An entry of a list that the user may not see is null there, and the rest is still right.
fn is_in_a_list(error: &serde_json::Value) -> bool {
    error["path"].as_array().is_some_and(|path| path.iter().any(serde_json::Value::is_u64))
}

fn offline(e: ureq::Error) -> ApiError {
    ApiError::Offline(Box::new(e))
}

fn classify(reply: &Reply) -> ApiError {
    let header = |name: &str| reply.headers.get(name).and_then(|v| v.to_str().ok());
    let message = serde_json::from_str::<serde_json::Value>(&reply.body)
        .ok()
        .and_then(|v| {
            let mut message = v["message"].as_str()?.to_string();
            // Validation errors keep the useful part in `errors`.
            for e in v["errors"].as_array().into_iter().flatten() {
                if let Some(detail) = e["message"].as_str().or(e.as_str()) {
                    message = format!("{message}: {detail}");
                }
            }
            Some(message)
        })
        .unwrap_or_else(|| "no explanation".into());
    let limited = header("x-ratelimit-remaining") == Some("0")
        || header("retry-after").is_some()
        || message.contains("rate limit");
    match reply.status {
        401 => ApiError::SignedOut,
        403 | 429 if limited => {
            let wait = header("retry-after").and_then(|v| v.parse::<u64>().ok()).map(|s| now() + s);
            let reset = header("x-ratelimit-reset")
                .and_then(|v| v.parse().ok())
                .filter(|_| header("x-ratelimit-remaining") == Some("0"));
            ApiError::RateLimited { until: wait.or(reset).unwrap_or(now() + 60) }
        }
        403 if header("x-github-sso").is_some() || message.contains("SAML") => {
            ApiError::NeedsSso { url: header("x-github-sso").and_then(|v| v.split("url=").nth(1)).map(str::to_string) }
        }
        403 if message.contains("OAuth App access restrictions") => ApiError::AppBlocked(message),
        404 | 410 => ApiError::NotFound,
        status => ApiError::Status { status, message },
    }
}

fn next_link(header: &str) -> Option<String> {
    header.split(',').find_map(|part| {
        let (url, rel) = part.split_once(';')?;
        rel.contains("rel=\"next\"").then(|| url.trim().trim_start_matches('<').trim_end_matches('>').to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_next_page() {
        let link = r#"<https://api.github.com/notifications?page=1>; rel="prev", <https://api.github.com/notifications?page=3>; rel="next""#;
        assert_eq!(next_link(link).as_deref(), Some("https://api.github.com/notifications?page=3"));
        assert_eq!(next_link(r#"<https://x/?page=1>; rel="first""#), None);
    }

    #[test]
    fn only_errors_about_an_entry_are_left_out() {
        let error = |path: serde_json::Value| serde_json::json!({ "type": "FORBIDDEN", "path": path });
        assert!(is_in_a_list(&error(serde_json::json!(["list", "nodes", 3, "closingIssuesReferences"]))));
        assert!(!is_in_a_list(&error(serde_json::json!(["repository"]))));
        assert!(!is_in_a_list(&serde_json::json!({ "type": "RATE_LIMITED" })));
    }

    #[test]
    fn background_work_stops_at_half() {
        let soon = now() + 600;
        assert!(Budget { limit: 5000, remaining: 2501, reset: soon }.allows_background());
        assert!(!Budget { limit: 5000, remaining: 2500, reset: soon }.allows_background());
        assert!(Budget { limit: 5000, remaining: 0, reset: now() - 1 }.allows_background());
    }
}
