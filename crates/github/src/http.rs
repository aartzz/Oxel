//! One HTTP client for the REST and GraphQL APIs: conditional requests, rate limits, clear errors.

use std::{
    io::Read,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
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
const BYTES: &str = "application/octet-stream";
const PATCH: &str = "application/vnd.github.patch";
/// Where GitHub takes the files of releases. Besides the API, the only place that may see a token.
const UPLOADS: &str = "https://uploads.github.com";
pub const API_VERSION: &str = "2022-11-28";

/// Why there is no answer yet: GitHub works some numbers out when they are asked for.
pub const COUNTING: &str = "it is still counting";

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
    /// The `gh` command was to do it and couldn't. Says what would help.
    #[error("{0}")]
    Gh(String),
    #[error("not found, or you have no access")]
    NotFound,
    /// GitHub works in the background on something this needs, such as a fork.
    #[error("GitHub isn't done yet: {0}")]
    NotReady(String),
    /// What GitHub refused, or with 0 what Oxel refuses by itself.
    #[error("{}", refusal(*.status, .message))]
    Status { status: u16, message: String },
    #[error("could not write the file: {0}")]
    Disk(#[source] std::io::Error),
    #[error("could not read the file: {0}")]
    Unreadable(#[source] std::io::Error),
    /// The user stopped it.
    #[error("canceled")]
    Canceled,
    #[error("GitHub sent something unexpected: {0}")]
    Decode(#[from] serde_json::Error),
    #[error(transparent)]
    Session(#[from] crate::session::SessionError),
}

fn refusal(status: u16, message: &str) -> String {
    if status == 0 { message.into() } else { format!("GitHub answered {status}: {message}") }
}

impl ApiError {
    /// An answer linked to some other server. It mustn't see a token.
    pub fn elsewhere() -> Self {
        Self::Status { status: 0, message: "refused to send credentials to another server".into() }
    }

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

/// One request, however it gets to GitHub.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    pub method: &'a Method,
    /// From the first slash, or the whole address of a further page.
    pub path: &'a str,
    pub accept: &'a str,
    pub etag: Option<&'a str>,
    pub body: Option<&'a str>,
}

/// GitHub's answer, whatever its status.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: String,
    /// It was counted against another app's budget, not Oxel's.
    pub elsewhere: bool,
}

impl Answer {
    /// Why GitHub refused.
    pub fn refusal(&self) -> ApiError {
        classify(self)
    }

    /// The organization that kept Oxel out, if that is the answer. Queries say so in an answer
    /// that is otherwise fine.
    pub fn blocked_by(&self) -> Option<String> {
        if !self.body.contains(BLOCKED) {
            return None;
        }
        let answer: serde_json::Value = serde_json::from_str(&self.body).ok()?;
        let message = match self.status {
            403 => answer["message"].as_str(),
            200 => {
                let mut errors = answer["errors"].as_array()?.iter().filter(|e| !is_in_a_list(e));
                errors.find_map(|e| e["message"].as_str().filter(|m| m.contains(BLOCKED)))
            }
            _ => None,
        };
        blocking_owner(message?).map(String::from)
    }
}

/// GitHub's words when an organization hasn't approved an app.
const BLOCKED: &str = "OAuth App access restrictions";

/// The organization in GitHub's words about it: "… the `acme` organization has enabled OAuth App
/// access restrictions …"
pub fn blocking_owner(message: &str) -> Option<&str> {
    let before = message.split_once(BLOCKED)?.0;
    before.rsplit('`').nth(1).filter(|name| !name.is_empty())
}

/// A file for a release.
#[derive(Debug, Clone, Copy)]
pub struct Upload<'a> {
    /// The `upload_url` that GitHub gave the release, as it is.
    pub to: &'a str,
    pub file: &'a Path,
    pub name: &'a str,
    /// What the page of the release shows instead of the name.
    pub label: Option<&'a str>,
    pub kind: &'a str,
}

/// Hears how many bytes are through so far. `false` stops the transfer.
pub type Progress<'a> = dyn Fn(u64) -> bool + 'a;

/// How requests get to GitHub, and as whom. What it returns is GitHub's answer, refusals included:
/// an error means that there was none.
pub trait Way: Send + Sync {
    fn send(&self, ask: &Ask<'_>) -> Result<Answer, ApiError>;

    /// Reads a long answer piece by piece. Meant for files, which GitHub keeps on other servers.
    fn stream(&self, path: &str, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError>;

    /// Reads the bytes of a release's file, or of its code as an archive.
    fn stream_file(&self, path: &str, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError>;

    /// Reads a pull request, a commit or a comparison as a patch of at most `most` bytes.
    fn patch(&self, path: &str, most: usize) -> Result<Vec<u8>, ApiError>;

    /// Sends a file to a release, piece by piece.
    fn upload(&self, upload: &Upload<'_>, progress: &Progress<'_>) -> Result<Answer, ApiError>;
}

/// Oxel's own login. The way everything goes unless an organization keeps Oxel out.
pub struct Direct {
    agent: ureq::Agent,
    base: Arc<str>,
    uploads: Arc<str>,
    session: Arc<Session>,
}

/// Talks to GitHub as one account. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    pub(crate) way: Arc<dyn Way>,
    budgets: Arc<Mutex<Budgets>>,
    read_only: bool,
}

/// How long a log or a download may take.
const LONG: Duration = Duration::from_secs(15 * 60);
/// How long a file of a release may take. They have up to 2 GB.
const VERY_LONG: Duration = Duration::from_secs(12 * 60 * 60);

/// How long a file may stand still. Whoever cancels one, or quits, waits this long at most.
const STALLED: Duration = Duration::from_secs(60);

/// Counts what is read, and stops when nobody wants the rest.
struct Counted<'a> {
    file: std::fs::File,
    sent: u64,
    /// What GitHub was told. A file that grows or shrinks meanwhile can't change it.
    length: u64,
    stopped: &'a AtomicBool,
    progress: &'a Progress<'a>,
}

impl Read for Counted<'_> {
    fn read(&mut self, piece: &mut [u8]) -> std::io::Result<usize> {
        // Once GitHub has all of it, nothing is left to stop: its answer says what became of the file.
        if !(self.progress)(self.sent) && (self.sent < self.length || self.length == 0) {
            self.stopped.store(true, Ordering::Relaxed);
            return Err(std::io::Error::other("canceled"));
        }
        let left = usize::try_from(self.length - self.sent).unwrap_or(usize::MAX).min(piece.len());
        let read = self.file.read(&mut piece[..left])?;
        if read == 0 && left > 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.sent += read as u64;
        Ok(read)
    }
}

impl Direct {
    pub fn new(session: Arc<Session>, base: &str) -> Self {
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
        let base = base.trim_end_matches('/');
        // The fake GitHub has one address for everything.
        let uploads = if base == API { UPLOADS.into() } else { format!("{base}/uploads") };
        Self { agent, base: base.into(), uploads: uploads.into(), session }
    }

    /// The address for a file, if `to` is where GitHub takes files. GitHub ends it with a hint
    /// about the names it takes: `…/assets{?name,label}`.
    fn upload_address(&self, upload: &Upload<'_>) -> Result<String, ApiError> {
        let to = upload.to.split('{').next().unwrap_or_default();
        if !to.strip_prefix(&*self.uploads).is_some_and(|rest| rest.starts_with('/')) || to.contains(['?', '#']) {
            return Err(ApiError::elsewhere());
        }
        let label = upload.label.map(|label| format!("&label={}", encode(label))).unwrap_or_default();
        Ok(format!("{to}?name={}{label}", encode(upload.name)))
    }

    fn upload_once(&self, upload: &Upload<'_>, progress: &Progress<'_>, token: &str) -> Result<Answer, ApiError> {
        let url = self.upload_address(upload)?;
        let file = std::fs::File::open(upload.file).map_err(ApiError::Unreadable)?;
        let length = file.metadata().map_err(ApiError::Unreadable)?.len();
        let stopped = AtomicBool::new(false);
        let mut body = Counted { file, sent: 0, length, stopped: &stopped, progress };
        let request = Request::builder()
            .method(Method::POST)
            .uri(url)
            .header("Accept", JSON)
            .header("Authorization", format!("Bearer {token}"))
            .header("X-GitHub-Api-Version", API_VERSION)
            .header("Content-Type", upload.kind)
            .header("Content-Length", length)
            .body(ureq::SendBody::from_reader(&mut body))
            .map_err(|e| offline(e.into()))?;
        // It answers by itself. Whoever sends us elsewhere doesn't get the file.
        let request = self.agent.configure_request(request).timeout_global(Some(VERY_LONG)).max_redirects(0);
        let request = request.timeout_per_read(Some(STALLED)).timeout_per_write(Some(STALLED)).build();
        let reply = self.agent.run(request);
        if stopped.load(Ordering::Relaxed) {
            return Err(ApiError::Canceled);
        }
        if reply.is_err() && upload.file.metadata().is_ok_and(|now| now.len() < length) {
            return Err(ApiError::Unreadable(std::io::Error::other("it got shorter meanwhile")));
        }
        let mut reply = reply.map_err(offline)?;
        let text = reply.body_mut().with_config().limit(1 << 20).read_to_string().map_err(offline)?;
        Ok(Answer { status: reply.status().as_u16(), headers: reply.headers().clone(), body: text, elsewhere: false })
    }

    fn once(&self, ask: &Ask<'_>, token: &str) -> Result<Answer, ApiError> {
        let mut reply = self.open(ask, token, None)?;
        let body = reply.body_mut().with_config().limit(64 << 20).read_to_string().map_err(offline)?;
        Ok(Answer { status: reply.status().as_u16(), headers: reply.headers().clone(), body, elsewhere: false })
    }

    fn open(&self, ask: &Ask<'_>, token: &str, patience: Option<Duration>) -> Result<Response<ureq::Body>, ApiError> {
        let path = ask.path;
        let url = if path.starts_with("http") { path.to_string() } else { format!("{}{path}", self.base) };
        // Never send the token anywhere but GitHub, whatever a response links to.
        if !url.strip_prefix(&*self.base).is_some_and(|rest| rest.starts_with(['/', '?'])) {
            return Err(ApiError::elsewhere());
        }
        let mut request = Request::builder()
            .method(ask.method)
            .uri(url)
            .header("Accept", ask.accept)
            .header("Authorization", format!("Bearer {token}"))
            .header("X-GitHub-Api-Version", API_VERSION);
        if let Some(etag) = ask.etag {
            request = request.header("If-None-Match", etag);
        }
        match ask.body {
            Some(body) => {
                let request = request.header("Content-Type", "application/json").body(body.to_string());
                self.agent.run(request.map_err(|e| offline(e.into()))?)
            }
            None => {
                let request = request.body(()).map_err(|e| offline(e.into()))?;
                match patience {
                    Some(time) => {
                        let request = self.agent.configure_request(request).timeout_global(Some(time));
                        self.agent.run(request.timeout_per_read(Some(STALLED)).build())
                    }
                    None => self.agent.run(request),
                }
            }
        }
        .map_err(offline)
    }
}

impl Way for Direct {
    /// Renews the token once if GitHub says it's no longer good.
    fn send(&self, ask: &Ask<'_>) -> Result<Answer, ApiError> {
        let token = self.session.token()?;
        let answer = self.once(ask, &token)?;
        if answer.status == 401 {
            let token = self.session.renew_if_still(&token)?;
            return self.once(ask, &token);
        }
        Ok(answer)
    }

    fn stream(&self, path: &str, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError> {
        self.stream_as(path, JSON, LONG, each)
    }

    fn stream_file(&self, path: &str, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError> {
        // An artifact is asked for as JSON and answered with an address, unlike a release's file.
        let accept = match path {
            path if path.contains("/actions/artifacts/") => JSON,
            path if path.split('/').nth(4) == Some("contents") => RAW,
            path if path.contains("/git/blobs/") => RAW,
            _ => BYTES,
        };
        self.stream_as(path, accept, VERY_LONG, each)
    }

    /// Follows a renamed repository by itself, so that no other server is ever asked.
    fn patch(&self, path: &str, most: usize) -> Result<Vec<u8>, ApiError> {
        let mut token = self.session.token()?;
        let mut url = format!("{}{path}", self.base);
        let (mut renewed, mut hops) = (false, 0);
        loop {
            if !url.strip_prefix(&*self.base).is_some_and(|rest| rest.starts_with('/')) {
                return Err(ApiError::elsewhere());
            }
            let request = Request::builder()
                .uri(&url)
                .header("Accept", PATCH)
                .header("Authorization", format!("Bearer {token}"))
                .header("X-GitHub-Api-Version", API_VERSION)
                .body(())
                .map_err(|e| offline(e.into()))?;
            let request = self.agent.configure_request(request).max_redirects(0).timeout_global(Some(LONG)).build();
            let mut reply = self.agent.run(request).map_err(offline)?;
            let status = reply.status().as_u16();
            match status {
                401 if !renewed => {
                    token = self.session.renew_if_still(&token)?;
                    renewed = true;
                }
                301 | 302 | 307 | 308 if hops < 3 => {
                    let to = reply.headers().get("location").and_then(|to| to.to_str().ok()).unwrap_or_default();
                    url = if to.starts_with('/') { format!("{}{to}", self.base) } else { to.to_owned() };
                    hops += 1;
                }
                200..=299 => {
                    let mut bytes = vec![];
                    let body = reply.body_mut().with_config().limit(u64::MAX).reader();
                    body.take((most as u64).saturating_add(1))
                        .read_to_end(&mut bytes)
                        .map_err(|e| offline(e.into()))?;
                    if bytes.len() > most {
                        let message = format!("the patch is larger than {} MB", most >> 20);
                        return Err(ApiError::Status { status: 0, message });
                    }
                    return Ok(bytes);
                }
                _ => {
                    let body = reply.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
                    return Err(Answer { status, headers: reply.headers().clone(), body, elsewhere: false }.refusal());
                }
            }
        }
    }

    fn upload(&self, upload: &Upload<'_>, progress: &Progress<'_>) -> Result<Answer, ApiError> {
        let token = self.session.token()?;
        let answer = self.upload_once(upload, progress, &token)?;
        if answer.status == 401 {
            let token = self.session.renew_if_still(&token)?;
            return self.upload_once(upload, progress, &token);
        }
        Ok(answer)
    }
}

impl Direct {
    fn stream_as(
        &self,
        path: &str,
        accept: &str,
        patience: Duration,
        each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<(), ApiError> {
        let ask = Ask { method: &Method::GET, path, accept, etag: None, body: None };
        let mut token = self.session.token()?;
        let mut reply = self.open(&ask, &token, Some(patience))?;
        if reply.status() == 401 {
            token = self.session.renew_if_still(&token)?;
            reply = self.open(&ask, &token, Some(patience))?;
        }
        let status = reply.status().as_u16();
        if !(200..300).contains(&status) {
            let body = reply.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
            return Err(Answer { status, headers: reply.headers().clone(), body, elsewhere: false }.refusal());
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
}

impl Client {
    pub fn new(session: Arc<Session>) -> Self {
        Self::with_base(session, API)
    }

    pub fn with_base(session: Arc<Session>, base: &str) -> Self {
        Self::over(Arc::new(Direct::new(session, base)))
    }

    pub fn over(way: Arc<dyn Way>) -> Self {
        Self {
            way,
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

    /// Text such as a log. Of a very long one only the last `keep` bytes, from the start of a
    /// line; the second value tells whether something is missing.
    pub fn tail(&self, path: &str, keep: usize) -> Result<(String, bool), ApiError> {
        let (mut text, mut cut) = (Vec::new(), false);
        self.way.stream(path, &mut |piece| {
            text.extend_from_slice(piece);
            if text.len() > keep.saturating_mul(2) {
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
        let streamed = self.way.stream(path, &mut |piece| std::io::Write::write_all(&mut file, piece));
        // Close the handle before renaming or removing (required on Windows).
        drop(file);
        let result = streamed.and_then(|()| std::fs::rename(&part, to).map_err(ApiError::Disk));
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result
    }

    /// Saves a file of a release, or its code as an archive. Hears about it like `upload`.
    pub fn download_file(
        &self,
        path: &str,
        to: &mut dyn std::io::Write,
        progress: &Progress<'_>,
    ) -> Result<(), ApiError> {
        let (mut got, mut stopped) = (0, false);
        let result = self.way.stream_file(path, &mut |piece| {
            to.write_all(piece)?;
            got += piece.len() as u64;
            stopped = !progress(got);
            if stopped { Err(std::io::Error::other("canceled")) } else { Ok(()) }
        });
        if stopped { Err(ApiError::Canceled) } else { result }
    }

    /// Adds a file to a release and returns what GitHub says about it. The file isn't loaded into
    /// memory. A file with the same name isn't replaced: GitHub refuses it.
    pub fn upload(&self, upload: &Upload<'_>, progress: &Progress<'_>) -> Result<String, ApiError> {
        self.check_writable()?;
        let answer = self.way.upload(upload, progress)?;
        if (200..300).contains(&answer.status) { Ok(answer.body) } else { Err(answer.refusal()) }
    }

    fn send(
        &self,
        method: Method,
        path: &str,
        accept: &str,
        etag: Option<&str>,
        body: Option<&str>,
    ) -> Result<Answer, ApiError> {
        let answer = self.way.send(&Ask { method: &method, path, accept, etag, body })?;
        if !answer.elsewhere {
            self.note_budget(&answer.headers);
        }
        match answer.status {
            200..=299 | 304 => Ok(answer),
            _ => Err(answer.refusal()),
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
        if reply.status == 202 {
            return Err(ApiError::NotReady(COUNTING.into()));
        }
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

    /// Like `write`, but returns `(status, body)` for 409 Conflict too so callers can inspect the
    /// conflict body (such as an in-progress async merge's uuid).
    pub fn write_or_conflict(
        &self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<(u16, String), ApiError> {
        self.check_writable()?;
        let body = body.map(|b| b.to_string());
        let answer = self.way.send(&Ask { method: &method, path, accept: FULL, etag: None, body: body.as_deref() })?;
        if !answer.elsewhere {
            self.note_budget(&answer.headers);
        }
        match answer.status {
            200..=299 | 409 => Ok((answer.status, answer.body)),
            _ => Err(answer.refusal()),
        }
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
        if !is_read_only_graphql(query) {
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
                message if message.contains(BLOCKED) => ApiError::AppBlocked(message),
                message if message.contains("SAML enforcement") => ApiError::NeedsSso { url: None },
                message => ApiError::Status { status: reply.status, message },
            },
        });
        match error {
            Some(e @ ApiError::RateLimited { .. }) => Err(e),
            // Indexing would panic if the answer isn't an object.
            error => Ok((answer.get_mut("data").map(serde_json::Value::take).unwrap_or_default(), error)),
        }
    }
}

/// Fail-closed check for read-only GraphQL documents (mirrors `gh::api::only_asks`).
fn is_read_only_graphql(query: &str) -> bool {
    let mut rest = query.trim_start();
    while rest.starts_with('#') {
        rest = rest.split_once('\n').map_or("", |(_, tail)| tail).trim_start();
    }
    (rest.starts_with("query") || rest.starts_with('{'))
        && !query.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == "mutation")
}

/// An entry of a list that the user may not see is null there, and the rest is still right.
/// So is one of several repositories asked for by name, as `r0`, `r1` and so on.
fn is_in_a_list(error: &serde_json::Value) -> bool {
    let named = |name: &str| name.strip_prefix('r').is_some_and(|n| n.parse::<u16>().is_ok());
    let Some(path) = error["path"].as_array() else { return false };
    path.iter().any(serde_json::Value::is_u64) || path.first().and_then(|p| p.as_str()).is_some_and(named)
}

fn offline(e: ureq::Error) -> ApiError {
    ApiError::Offline(Box::new(e))
}

fn classify(reply: &Answer) -> ApiError {
    let header = |name: &str| reply.headers.get(name).and_then(|v| v.to_str().ok());
    let message = serde_json::from_str::<serde_json::Value>(&reply.body)
        .ok()
        .and_then(|v| {
            let mut message = v["message"].as_str()?.to_string();
            // Validation errors keep the useful part in `errors`.
            for e in v["errors"].as_array().into_iter().flatten() {
                // Some have only a field and a code: `tag_name`, `already_exists`.
                let code = || Some(format!("{} {}", e["field"].as_str()?, e["code"].as_str()?).replace('_', " "));
                if let Some(detail) = e["message"].as_str().or(e.as_str()).map(String::from).or_else(code) {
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
            let wait = header("retry-after").and_then(|v| v.parse::<u64>().ok()).map(|s| now().saturating_add(s));
            let reset = header("x-ratelimit-reset")
                .and_then(|v| v.parse().ok())
                .filter(|_| header("x-ratelimit-remaining") == Some("0"));
            ApiError::RateLimited { until: wait.or(reset).unwrap_or_else(|| now().saturating_add(60)) }
        }
        403 if header("x-github-sso").is_some() || message.contains("SAML") => ApiError::NeedsSso {
            url: header("x-github-sso")
                .and_then(|v| v.split("url=").nth(1))
                .and_then(|rest| rest.split(';').next())
                .map(|s| s.trim().to_string()),
        },
        403 if message.contains(BLOCKED) => ApiError::AppBlocked(message),
        403 if matches!(
            header("x-accepted-oauth-scopes"),
            Some("read:packages" | "write:packages" | "delete:packages")
        ) && header("x-oauth-scopes").is_some()
            && message.contains("scope") =>
        {
            ApiError::NeedsScope(message)
        }
        404 | 410 => ApiError::NotFound,
        status => ApiError::Status { status, message },
    }
}

/// A value in the query of an address.
fn encode(value: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    value.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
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
    fn package_scope_refusals_offer_sign_in() {
        let mut reply = Answer {
            status: 403,
            body: serde_json::json!({"message":"You need at least read:packages scope to list packages."}).to_string(),
            ..Default::default()
        };
        reply.headers.insert("x-oauth-scopes", "repo".parse().unwrap());
        reply.headers.insert("x-accepted-oauth-scopes", "read:packages".parse().unwrap());
        assert!(matches!(classify(&reply), ApiError::NeedsScope(_)));
        reply.body = r#"{"message":"Access denied"}"#.into();
        assert!(matches!(classify(&reply), ApiError::Status { .. }));
    }

    #[test]
    fn finds_the_next_page() {
        let link = r#"<https://api.github.com/notifications?page=1>; rel="prev", <https://api.github.com/notifications?page=3>; rel="next""#;
        assert_eq!(next_link(link).as_deref(), Some("https://api.github.com/notifications?page=3"));
        assert_eq!(next_link(r#"<https://x/?page=1>; rel="first""#), None);
    }

    #[test]
    fn tells_who_keeps_oxel_out() {
        let words = "Although you appear to have the correct authorization credentials, the `acme` organization has \
                     enabled OAuth App access restrictions, meaning that data access to third-parties is limited.";
        assert_eq!(blocking_owner(words), Some("acme"));
        assert_eq!(blocking_owner("Not Found"), None);
        let answer = |status, body: serde_json::Value| Answer { status, body: body.to_string(), ..Default::default() };
        let refused = serde_json::json!({ "message": words });
        assert_eq!(answer(403, refused.clone()).blocked_by().as_deref(), Some("acme"));
        // Someone's comment about it.
        assert_eq!(answer(200, serde_json::json!({ "body": words })).blocked_by(), None);
        let mut query = serde_json::json!({ "data": null, "errors": [refused] });
        assert_eq!(answer(200, query.clone()).blocked_by().as_deref(), Some("acme"));
        query["errors"][0]["path"] = serde_json::json!(["list", "nodes", 3]);
        assert_eq!(answer(200, query).blocked_by(), None);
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
