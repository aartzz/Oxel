//! The other way to GitHub: through the user's `gh` command, for owners that keep Oxel out.
//!
//! An organization can shut out apps it hasn't approved. GitHub's own `gh` is never shut out. So
//! where the user allowed it, requests about such an owner go through `gh api`, as the login with
//! the same name. Nothing else in this crate knows which way a request went.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use ::gh::{Call, Gh, GhError, LONG};
use github::{
    ApiError, HeaderMap, HeaderName, HeaderValue, Method,
    http::{API, API_VERSION, Answer, Ask, Direct, JSON, Progress, Upload, Way},
    ureq,
};
use serde_json::Value;
use store::{Change, Store};

use crate::{Config, Engine, Priority};

/// What is known about the user's `gh`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GhInfo {
    /// The user doesn't want Oxel to use it.
    Off,
    #[default]
    Looking,
    /// Missing or too old, and what would help.
    Trouble(String),
    Found {
        path: PathBuf,
        version: String,
        accounts: Vec<::gh::Account>,
    },
}

/// The one `gh` that all accounts share, and who may be asked for through it.
pub(crate) struct Desk {
    store: Arc<Store>,
    read_only: bool,
    /// GitHub's address. On a fake one only a `gh` that the settings name is used, or a test would
    /// reach the real GitHub.
    base: String,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    off: bool,
    path: String,
    gh: Option<Arc<Gh>>,
    info: GhInfo,
    asked: bool,
    owners: HashMap<u64, Vec<String>>,
}

fn owners_key(account: u64) -> String {
    format!("gh_owners:{account}")
}

impl Desk {
    pub(crate) fn new(store: Arc<Store>, config: &Config) -> Self {
        let base = config.api.trim_end_matches('/').to_string();
        let state = State { off: config.gh.is_none(), path: config.gh.clone().unwrap_or_default(), ..State::default() };
        Self { store, read_only: config.read_only, base, state: Mutex::new(state) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_on(&self, state: &State) -> bool {
        !state.off && (self.base == API || !state.path.trim().is_empty())
    }

    fn owners(&self, account: u64) -> Vec<String> {
        let read = || self.store.setting(&owners_key(account)).ok().flatten().unwrap_or_default();
        self.state().owners.entry(account).or_insert_with(read).clone()
    }

    /// Whether the user wants requests about this owner to go through `gh`.
    fn allows(&self, account: u64, owner: &str) -> bool {
        let on = self.is_on(&self.state());
        on && self.owners(account).iter().any(|o| o.eq_ignore_ascii_case(owner))
    }

    pub(crate) fn forget(&self, account: u64) {
        let _ = self.store.forget_setting(&owners_key(account));
        self.state().owners.remove(&account);
    }

    pub(crate) fn login(&self, account: u64) -> Option<String> {
        self.store.accounts().ok()?.into_iter().find(|a| a.id == account).map(|a| a.login)
    }

    /// Finds it, unless that was done before and it is still there. Every use of `gh` starts here,
    /// so this also holds back what the user doesn't want.
    pub(crate) fn find(&self) -> Result<Arc<Gh>, GhError> {
        let (known, path) = {
            let state = self.state();
            if !self.is_on(&state) {
                return Err(GhError::Off);
            }
            (state.gh.clone(), state.path.clone())
        };
        if let Some(gh) = known.filter(|gh| gh.path().exists()) {
            return Ok(gh);
        }
        let gh = Arc::new(Gh::find(&path, self.read_only)?);
        let mut state = self.state();
        if state.path == path {
            state.gh = Some(gh.clone());
        }
        Ok(gh)
    }

    fn look(&self) {
        let path = self.state().path.clone();
        let found = self.find().and_then(|gh| {
            let accounts = gh.accounts()?;
            Ok(GhInfo::Found { path: gh.path().into(), version: gh.version().to_string(), accounts })
        });
        let mut state = self.state();
        // The settings may have changed meanwhile, and then someone else is looking.
        if state.path == path {
            state.info = found.unwrap_or_else(|e| GhInfo::Trouble(e.to_string()));
        }
    }

    /// Sends one request through `gh`.
    fn ask(&self, account: u64, ask: &Ask<'_>) -> Result<Answer, ApiError> {
        let login = self.login(account).ok_or(ApiError::SignedOut)?;
        let path = self.own(ask.path)?;
        let mut headers = vec![("Accept", ask.accept), ("X-GitHub-Api-Version", API_VERSION)];
        headers.extend(ask.etag.map(|etag| ("If-None-Match", etag)));
        let call = Call { method: ask.method.as_str(), path, headers: &headers, body: ask.body };
        let answer = answer(self.find().and_then(|gh| gh.api(&call, &login)).map_err(refusal)?);
        match missing_scope(&answer) {
            Some(scope) => Err(refusal(GhError::NeedsScope(scope))),
            None => Ok(answer),
        }
    }

    fn stream(
        &self,
        account: u64,
        path: &str,
        each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<(), ApiError> {
        let login = self.login(account).ok_or(ApiError::SignedOut)?;
        let headers = [("Accept", JSON), ("X-GitHub-Api-Version", API_VERSION)];
        let call = Call { method: "GET", path: self.own(path)?, headers: &headers, body: None };
        let given = answer(self.find().and_then(|gh| gh.api_into(&call, &login, LONG, each)).map_err(refusal)?);
        if (200..300).contains(&given.status) { Ok(()) } else { Err(given.refusal()) }
    }

    /// The address without GitHub's name, which `gh` puts there itself. A link to anywhere else is
    /// refused, as [`Direct`] does.
    fn own<'a>(&self, path: &'a str) -> Result<&'a str, ApiError> {
        let rest = [API, &self.base].iter().find_map(|base| path.strip_prefix(*base)).unwrap_or(path);
        match rest {
            "/graphql" => Ok("graphql"),
            rest if rest.starts_with('/') => Ok(rest),
            _ => Err(ApiError::elsewhere()),
        }
    }
}

fn answer(given: ::gh::Answer) -> Answer {
    let mut headers = HeaderMap::new();
    for (name, value) in &given.headers {
        if let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value)) {
            headers.append(name, value);
        }
    }
    let body = String::from_utf8_lossy(&given.body).into_owned();
    Answer { status: given.status, headers, body, elsewhere: true }
}

pub(crate) fn refusal(e: GhError) -> ApiError {
    let offline = |e: ureq::Error| ApiError::Offline(Box::new(e));
    match e {
        GhError::ReadOnly => ApiError::ReadOnly,
        GhError::Offline { arrived: false } => offline(ureq::Error::ConnectionFailed),
        GhError::Offline { arrived: true } => {
            offline(ureq::Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionReset)))
        }
        GhError::TimedOut(_) => offline(ureq::Error::Timeout(ureq::Timeout::Global)),
        GhError::Disk(e) => ApiError::Disk(std::io::Error::other(e)),
        e => ApiError::Gh(e.to_string()),
    }
}

/// The permission that the login of `gh` lacks. Without this the page would offer to sign in to
/// Oxel again, which wouldn't help.
fn missing_scope(answer: &Answer) -> Option<String> {
    if answer.status != 200 || !answer.body.contains("INSUFFICIENT_SCOPES") {
        return None;
    }
    let body: Value = serde_json::from_str(&answer.body).ok()?;
    let error = body["errors"].as_array()?.iter().find(|e| e["type"] == "INSUFFICIENT_SCOPES")?;
    // "… requires one of the following scopes: ['read:project'], but your token has only …"
    let list = error["message"].as_str()?.split_once("following scopes: [")?.1;
    let scope = list.split('\'').nth(1)?;
    let known = |c: char| c.is_ascii_alphanumeric() || ":_".contains(c);
    // Enough for reading isn't enough for the next click.
    scope.chars().all(known).then(|| scope.strip_prefix("read:project").map_or(scope, |_| "project").to_string())
}

/// Whose repository or organization a request is about, as far as it says.
fn owner_of(ask: &Ask<'_>) -> Option<String> {
    let (path, query) = ask.path.split_once('?').unwrap_or((ask.path, ""));
    if path == "/graphql" {
        let body: Value = serde_json::from_str(ask.body?).ok()?;
        let given = |name: &str| body["variables"][name].as_str();
        let owner = given("owner").or_else(|| given("repo").and_then(|repo| Some(repo.split_once('/')?.0)));
        return owner.map(String::from).or_else(|| searched(given("text")?));
    }
    let mut parts = path.trim_start_matches('/').split('/');
    match (parts.next()?, parts.next()?) {
        ("repos" | "orgs", owner) => Some(owner.into()),
        ("user", "starred") => parts.next().map(String::from),
        ("search", _) => searched(&query.split('&').find_map(|p| p.strip_prefix("q="))?.replace("%3A", ":")),
        _ => None,
    }
}

/// The owner that a search is limited to, if there is only one.
fn searched(text: &str) -> Option<String> {
    let mut owners = text.split([' ', '+']).filter_map(|word| {
        let (kind, name) = word.split_once(':')?;
        let name = name.split("%2F").next()?.split('/').next()?;
        matches!(kind, "repo" | "org" | "user").then_some(name)
    });
    let first = owners.next()?;
    owners.all(|other| other.eq_ignore_ascii_case(first)).then(|| first.into())
}

/// Errors in the answer to a query. Each stands for something that isn't there.
fn gaps(answer: &Answer) -> usize {
    let body: Value = serde_json::from_str(&answer.body).unwrap_or_default();
    body["errors"].as_array().map_or(0, Vec::len)
}

/// Oxel's own login, and `gh` where the user allowed it.
pub(crate) struct Detour {
    account: u64,
    direct: Direct,
    desk: Arc<Desk>,
}

impl Detour {
    pub(crate) fn new(account: u64, direct: Direct, desk: Arc<Desk>) -> Self {
        Self { account, direct, desk }
    }
}

impl Way for Detour {
    fn send(&self, ask: &Ask<'_>) -> Result<Answer, ApiError> {
        if owner_of(ask).is_some_and(|owner| self.desk.allows(self.account, &owner)) {
            return self.desk.ask(self.account, ask);
        }
        let answer = self.direct.send(ask)?;
        // Not every request says whom it is about. A refused one did nothing, so asking again is safe.
        if !answer.blocked_by().is_some_and(|owner| self.desk.allows(self.account, &owner)) {
            return Ok(answer);
        }
        // A query about several owners has answers from the others, which are worth keeping.
        let partly = answer.status == 200
            && serde_json::from_str::<Value>(&answer.body)
                .is_ok_and(|body| body["data"].as_object().is_some_and(|data| data.values().any(|v| !v.is_null())));
        match self.desk.ask(self.account, ask) {
            Ok(better) if !partly || gaps(&better) < gaps(&answer) => Ok(better),
            Err(e) if !partly => Err(e),
            _ => Ok(answer),
        }
    }

    fn stream(&self, path: &str, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError> {
        let ask = Ask { method: &Method::GET, path, accept: JSON, etag: None, body: None };
        if owner_of(&ask).is_some_and(|owner| self.desk.allows(self.account, &owner)) {
            return self.desk.stream(self.account, path, each);
        }
        self.direct.stream(path, each)
    }

    fn stream_file(&self, path: &str, each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> Result<(), ApiError> {
        if path.contains("/actions/artifacts/") {
            return self.stream(path, each);
        }
        self.direct.stream_file(path, each)
    }

    fn patch(&self, path: &str, most: usize) -> Result<Vec<u8>, ApiError> {
        self.direct.patch(path, most)
    }

    /// gh can't say how far it is, so files always go with Oxel's own login.
    fn upload(&self, upload: &Upload<'_>, progress: &Progress<'_>) -> Result<Answer, ApiError> {
        self.direct.upload(upload, progress)
    }
}

impl Engine {
    /// Follows the settings: whether Oxel may use `gh`, and where it is. An empty path means
    /// looking for it.
    pub fn set_gh(&self, on: bool, path: &str) {
        let mut state = self.inner.desk.state();
        if (state.off, state.path.as_str()) != (!on, path) {
            (state.off, state.path) = (!on, path.into());
            (state.gh, state.info, state.asked) = (None, GhInfo::Looking, false);
        }
    }

    /// What is known about `gh`. The first time this only starts looking, and a change of
    /// status follows.
    pub fn gh(&self) -> GhInfo {
        let desk = &self.inner.desk;
        let mut state = desk.state();
        if !desk.is_on(&state) {
            return GhInfo::Off;
        }
        if !std::mem::replace(&mut state.asked, true) {
            drop(state);
            self.look_for_gh();
            return GhInfo::Looking;
        }
        state.info.clone()
    }

    /// Looks again, for example after the user installed it or signed in to it.
    pub fn look_for_gh(&self) {
        let mut state = self.inner.desk.state();
        (state.info, state.asked) = (GhInfo::Looking, true);
        drop(state);
        self.spawn(|inner| {
            inner.desk.look();
            let blocked: Vec<_> = inner.state().blocked.keys().cloned().collect();
            for (account, key) in blocked {
                inner.store.announce(Change::Page(account, key));
            }
            inner.store.announce(Change::Status(0));
        });
    }

    /// Whether `gh` can stand in for this account, or what would help. `None` while that isn't
    /// known, and if the user doesn't want it.
    pub fn gh_for(&self, account: u64) -> Option<Result<(), String>> {
        match self.gh() {
            GhInfo::Off | GhInfo::Looking => None,
            GhInfo::Trouble(why) => Some(Err(why)),
            GhInfo::Found { accounts, .. } => {
                let login = self.inner.desk.login(account)?;
                let known = accounts.iter().any(|a| a.login.eq_ignore_ascii_case(&login));
                Some(if known { Ok(()) } else { Err(GhError::NotSignedIn(login).to_string()) })
            }
        }
    }

    /// Owners whose pages this account opens through `gh`.
    pub fn gh_owners(&self, account: u64) -> Vec<String> {
        self.inner.desk.owners(account)
    }

    /// Lets requests about `owner` go through `gh`, or stops that. What the organization refused
    /// before is asked for again.
    pub fn use_gh(&self, account: u64, owner: &str, on: bool) -> store::Result<()> {
        let mut owners = self.gh_owners(account);
        owners.retain(|o| !o.eq_ignore_ascii_case(owner));
        if on {
            owners.push(owner.into());
        }
        self.inner.store.set_setting(&owners_key(account), &owners)?;
        self.inner.desk.state().owners.insert(account, owners);
        if on {
            let owner = owner.to_lowercase();
            let blocked: Vec<_> = {
                let state = self.inner.state();
                let of = state.blocked.iter().filter(|((a, _), (_, o))| *a == account && *o == owner);
                of.map(|(_, (want, _))| want.clone()).collect()
            };
            for want in blocked {
                self.inner.want(account, want, Priority::Now, 0);
            }
        }
        self.inner.store.announce(Change::Status(account));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask<'a>(path: &'a str, body: Option<&'a str>) -> Ask<'a> {
        Ask { method: &Method::GET, path, accept: JSON, etag: None, body }
    }

    #[test]
    fn knows_whom_a_request_is_about() {
        let of = |path: &str| owner_of(&ask(path, None));
        assert_eq!(of("/repos/walled/vault/pulls/1?per_page=100").as_deref(), Some("walled"));
        assert_eq!(of("/orgs/walled/issue-types").as_deref(), Some("walled"));
        assert_eq!(of("/user/starred/walled/vault").as_deref(), Some("walled"));
        assert_eq!(of("/search/issues?q=is%3Aopen+repo%3Awalled%2Fvault&sort=x").as_deref(), Some("walled"));
        assert_eq!(of("/search/issues?q=repo%3Awalled%2Fvault+repo%3Aacme%2Frocket"), None);
        assert_eq!((of("/user"), of("/notifications?all=true"), of("/user/repos")), (None, None, None));
        let graph = |variables: Value| {
            let body = serde_json::json!({ "query": "query { x }", "variables": variables }).to_string();
            owner_of(&ask("/graphql", Some(&body)))
        };
        assert_eq!(graph(serde_json::json!({ "owner": "walled", "name": "vault" })).as_deref(), Some("walled"));
        assert_eq!(graph(serde_json::json!({ "repo": "walled/vault" })).as_deref(), Some("walled"));
        assert_eq!(graph(serde_json::json!({ "text": "is:pr repo:walled/vault" })).as_deref(), Some("walled"));
        assert_eq!(graph(serde_json::json!({ "input": { "id": "PR_1" } })), None);
    }

    #[test]
    fn a_missing_permission_of_gh_is_its_own_problem() {
        let message = "Your token has not been granted the required scopes to execute this query. The 'title' field \
                       requires one of the following scopes: ['read:project'], but your token has only been granted \
                       the: ['repo'] scopes.";
        let body = serde_json::json!({ "errors": [{ "type": "INSUFFICIENT_SCOPES", "message": message }] });
        let answer = Answer { status: 200, body: body.to_string(), ..Default::default() };
        assert_eq!(missing_scope(&answer).as_deref(), Some("project"));
        assert_eq!(missing_scope(&Answer { status: 200, body: "{}".into(), ..Default::default() }), None);
    }
}
