//! A fake GitHub server for tests.

pub mod demo;

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Request, Response, Server};

const WORKERS: usize = 4;
type Headers = Vec<(String, String)>;
type Query = Vec<(String, String)>;
type Pattern = (String, Option<Query>);
type Reply = (u16, Headers, String);
type AnyHook = Arc<dyn Fn(&Recorded) -> Option<(u16, Value)> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub if_none_match: Option<String>,
    pub authorization: Option<String>,
    pub accept: Option<String>,
    pub body: String,
    pub status: u16,
}

#[derive(Default)]
struct State {
    base_url: String,
    rate_remaining: u32,
    next_id: u64,
    users: HashMap<u64, String>,
    access_tokens: HashMap<String, u64>,
    refresh_tokens: HashMap<String, (u64, String)>,
    approval: Option<(u32, u64)>,
    /// What the last sign-in asked for.
    scope: String,
    gets: Vec<(Pattern, Value, Headers)>,
    fails: Vec<(String, Pattern, u16, Headers, Value)>,
    writes: Vec<(String, Pattern, u16, Value)>,
    graphql: Vec<(String, Value)>,
    on_any: Option<AnyHook>,
    recorded: Vec<Recorded>,
}

impl State {
    fn mint(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{}", self.next_id)
    }
    fn issue_pair(&mut self, uid: u64) -> Value {
        let (access, refresh) = (self.mint("fake-access"), self.mint("fake-refresh"));
        self.access_tokens.insert(access.clone(), uid);
        self.refresh_tokens.insert(refresh.clone(), (uid, access.clone()));
        json!({
            "access_token": access, "refresh_token": refresh,
            "expires_in": 28800, "refresh_token_expires_in": 15897600,
            "scope": self.scope.replace(' ', ","), "token_type": "bearer",
        })
    }
}

pub struct FakeGitHub {
    server: Arc<Server>,
    state: Arc<Mutex<State>>,
    offline: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    front_addr: SocketAddr,
    threads: Vec<JoinHandle<()>>,
    url: String,
}

impl FakeGitHub {
    pub fn start() -> Self {
        Self::start_on(0)
    }

    pub fn start_on(port: u16) -> Self {
        let server = Arc::new(Server::http("127.0.0.1:0").expect("bind backend"));
        let backend = server.server_addr().to_ip().expect("backend tcp addr");
        let front = TcpListener::bind(("127.0.0.1", port)).expect("bind frontend");
        let front_addr = front.local_addr().expect("frontend addr");
        let url = format!("http://127.0.0.1:{}", front_addr.port());
        let st = State { base_url: url.clone(), rate_remaining: 5000, ..State::default() };
        let state = Arc::new(Mutex::new(st));
        let (offline, shutdown) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let mut threads: Vec<_> = (0..WORKERS)
            .map(|_| {
                let (srv, st, sd) = (Arc::clone(&server), Arc::clone(&state), Arc::clone(&shutdown));
                thread::spawn(move || {
                    while !sd.load(Ordering::SeqCst) {
                        match srv.recv() {
                            Ok(req) => handle_request(req, &st),
                            Err(_) => break,
                        }
                    }
                })
            })
            .collect();
        let (off, sd) = (Arc::clone(&offline), Arc::clone(&shutdown));
        threads.push(thread::spawn(move || proxy_loop(front, backend, off, sd)));
        Self { server, state, offline, shutdown, front_addr, threads, url }
    }

    pub fn url(&self) -> String {
        self.url.clone()
    }
    pub fn add_user(&self, id: u64, login: &str) -> String {
        let mut st = self.state.lock().unwrap();
        st.users.insert(id, login.into());
        let tok = st.mint("fake-access");
        st.access_tokens.insert(tok.clone(), id);
        tok
    }
    pub fn add_user_with_token(&self, id: u64, login: &str, token: &str) {
        let mut st = self.state.lock().unwrap();
        st.users.insert(id, login.into());
        st.access_tokens.insert(token.into(), id);
    }
    pub fn on_any<F>(&self, f: F)
    where
        F: Fn(&Recorded) -> Option<(u16, Value)> + Send + Sync + 'static,
    {
        self.state.lock().unwrap().on_any = Some(Arc::new(f));
    }
    pub fn set(&self, path: &str, body: Value) {
        self.set_with_headers(path, body, &[]);
    }
    pub fn set_with_headers(&self, path: &str, body: Value, headers: &[(&str, &str)]) {
        let (mut st, pat, hdrs) = (self.state.lock().unwrap(), parse_pat(path), to_hdrs(headers));
        if let Some(r) = st.gets.iter_mut().find(|r| r.0 == pat) {
            (r.1, r.2) = (body, hdrs);
        } else {
            st.gets.push((pat, body, hdrs));
        }
    }
    pub fn fail_next(&self, method: &str, path: &str, status: u16, headers: &[(&str, &str)], body: Value) {
        let entry = (method.to_ascii_uppercase(), parse_pat(path), status, to_hdrs(headers), body);
        self.state.lock().unwrap().fails.push(entry);
    }
    pub fn on_write(&self, method: &str, path: &str, status: u16, body: Value) {
        let (mut st, m, pat) = (self.state.lock().unwrap(), method.to_ascii_uppercase(), parse_pat(path));
        if let Some(r) = st.writes.iter_mut().find(|r| r.0 == m && r.1 == pat) {
            (r.2, r.3) = (status, body);
        } else {
            st.writes.push((m, pat, status, body));
        }
    }
    pub fn on_graphql(&self, needle: &str, body: Value) {
        let mut st = self.state.lock().unwrap();
        if let Some(r) = st.graphql.iter_mut().find(|(n, _)| n == needle) {
            r.1 = body;
        } else {
            st.graphql.push((needle.into(), body));
        }
    }
    pub fn set_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
    }
    pub fn approve_sign_in_after(&self, pending_polls: u32, user_id: u64) {
        self.state.lock().unwrap().approval = Some((pending_polls, user_id));
    }
    pub fn expire(&self, access_token: &str) {
        self.state.lock().unwrap().access_tokens.remove(access_token);
    }
    pub fn requests(&self) -> Vec<Recorded> {
        self.state.lock().unwrap().recorded.clone()
    }
    pub fn clear_requests(&self) {
        self.state.lock().unwrap().recorded.clear();
    }
}

impl Drop for FakeGitHub {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.front_addr);
        for _ in 0..WORKERS {
            self.server.unblock();
        }
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

fn proxy_loop(front: TcpListener, backend: SocketAddr, off: Arc<AtomicBool>, sd: Arc<AtomicBool>) {
    for stream in front.incoming().flatten() {
        if sd.load(Ordering::SeqCst) {
            break;
        }
        if off.load(Ordering::SeqCst) {
            continue;
        }
        if let Ok(back) = TcpStream::connect(backend)
            && let (Ok(mut ci), Ok(mut bo)) = (stream.try_clone(), back.try_clone())
        {
            thread::spawn(move || {
                let _ = io::copy(&mut ci, &mut bo);
                let _ = bo.shutdown(Shutdown::Write);
            });
            thread::spawn(move || {
                let (mut bi, mut co) = (back, stream);
                let _ = io::copy(&mut bi, &mut co);
                let _ = co.shutdown(Shutdown::Write);
            });
        }
    }
}

fn handle_request(mut req: Request, state: &Mutex<State>) {
    let method = req.method().as_str().to_ascii_uppercase();
    let path = req.url().to_string();
    let inm = find_header(&req, "if-none-match");
    let auth = find_header(&req, "authorization");
    let accept = find_header(&req, "accept");
    let mut body = String::new();
    let read_ok = req.as_reader().read_to_string(&mut body).is_ok();

    let (status, headers, resp_body) = if !read_ok {
        let mut st = state.lock().unwrap();
        let (status, hdrs, resp_body) = reply(400, json!({"message": "Bad Request"}));
        finalize(&mut st, method, path, inm, auth, accept, body, status, hdrs, resp_body)
    } else {
        let hook = {
            let st = state.lock().unwrap();
            let (base, query) = path.split_once('?').map_or((path.as_str(), Vec::new()), |(b, q)| (b, parse_query(q)));
            let has_fail = st.fails.iter().any(|f| f.0 == method && pat_matches(&f.1, base, &query));
            let authed = auth
                .as_deref()
                .and_then(|v| v.strip_prefix("Bearer "))
                .is_some_and(|t| st.access_tokens.contains_key(t));
            if !has_fail && !base.starts_with("/login/") && authed { st.on_any.clone() } else { None }
        };
        let hook_reply = hook.and_then(|h| {
            let rec = Recorded {
                method: method.clone(),
                path: path.clone(),
                if_none_match: inm.clone(),
                authorization: auth.clone(),
                accept: accept.clone(),
                body: body.clone(),
                status: 0,
            };
            h(&rec)
        });
        let is_file = path.ends_with("/logs") || path.ends_with("/zip");
        let raw_accept =
            is_file || accept.as_deref().is_some_and(|a| a.contains(".html+json") || a.contains(".raw+json"));
        let mut st = state.lock().unwrap();
        let (status, hdrs, resp_body) = match hook_reply {
            Some((200, Value::String(raw))) if method == "GET" && raw_accept => {
                etag_reply(raw, Vec::new(), inm.as_deref())
            }
            Some((200, val)) if method == "GET" => etag_reply(val.to_string(), Vec::new(), inm.as_deref()),
            Some((204, _)) => (204, Vec::new(), String::new()),
            Some((status, val)) => reply(status, val),
            None => route(&mut st, &method, &path, inm.as_deref(), auth.as_deref(), &body),
        };
        finalize(&mut st, method, path, inm, auth, accept, body, status, hdrs, resp_body)
    };

    let mut resp = Response::from_string(resp_body).with_status_code(status);
    add_hdr(&mut resp, "Connection", "close");
    if status != 304 && status != 204 {
        add_hdr(&mut resp, "Content-Type", "application/json");
    }
    for (k, v) in headers {
        add_hdr(&mut resp, &k, &v);
    }
    let _ = req.respond(resp);
}

#[allow(clippy::too_many_arguments)]
fn finalize(
    st: &mut State,
    method: String,
    path: String,
    inm: Option<String>,
    auth: Option<String>,
    accept: Option<String>,
    body: String,
    status: u16,
    mut hdrs: Headers,
    resp_body: String,
) -> Reply {
    if !path.starts_with("/login/") {
        if status != 304 {
            st.rate_remaining = st.rate_remaining.saturating_sub(1);
        }
        let reset = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() + 3600;
        hdrs.extend([
            ("X-RateLimit-Limit".into(), "5000".into()),
            ("X-RateLimit-Remaining".into(), st.rate_remaining.to_string()),
            ("X-RateLimit-Reset".into(), reset.to_string()),
            ("X-RateLimit-Resource".into(), "core".into()),
        ]);
    }
    st.recorded.push(Recorded { method, path, if_none_match: inm, authorization: auth, accept, body, status });
    (status, hdrs, resp_body)
}

fn etag_reply(resp_body: String, mut hdrs: Headers, inm: Option<&str>) -> Reply {
    let etag = format!("\"{:016x}\"", fnv1a(resp_body.as_bytes()));
    hdrs.push(("ETag".into(), etag.clone()));
    if inm.is_some_and(|v| v.split(',').any(|t| t.trim() == etag)) {
        return (304, hdrs, String::new());
    }
    (200, hdrs, resp_body)
}

fn route(st: &mut State, method: &str, path: &str, inm: Option<&str>, auth: Option<&str>, body: &str) -> Reply {
    let (base, query) = path.split_once('?').map_or((path, Vec::new()), |(b, q)| (b, parse_query(q)));
    if let Some(i) = st.fails.iter().position(|f| f.0 == method && pat_matches(&f.1, base, &query)) {
        let (_, _, status, hdrs, val) = st.fails.remove(i);
        return (status, hdrs, val.to_string());
    }
    if base.starts_with("/login/") {
        return handle_login(st, method, base, body);
    }
    let Some(uid) = auth.and_then(|v| v.strip_prefix("Bearer ")).and_then(|t| st.access_tokens.get(t).copied()) else {
        return reply(401, json!({"message": "Bad credentials"}));
    };
    if method == "GET" {
        let hit = st
            .gets
            .iter()
            .find(|r| r.0.0 == base && r.0.1.as_deref() == Some(&query))
            .or_else(|| st.gets.iter().find(|r| r.0.0 == base && r.0.1.is_none()));
        let (resp_body, hdrs) = if let Some((_, val, h)) = hit {
            (val.to_string(), h.clone())
        } else if base == "/user" {
            let login = st.users.get(&uid).cloned().unwrap_or_default();
            let avatar = format!("{}/avatars/{uid}", st.base_url);
            (
                json!({"id": uid, "login": login, "name": login, "avatar_url": avatar, "type": "User"}).to_string(),
                Vec::new(),
            )
        } else {
            return reply(404, json!({"message": "Not Found"}));
        };
        return etag_reply(resp_body, hdrs, inm);
    }
    if method == "POST" && base == "/graphql" {
        let Ok(val) = serde_json::from_str::<Value>(body) else {
            return reply(400, json!({"message": "Invalid JSON"}));
        };
        let Some(q) = val.get("query").and_then(Value::as_str) else {
            return reply(400, json!({"message": "Missing query"}));
        };
        return match st.graphql.iter().find(|(n, _)| q.contains(n.as_str())) {
            Some((_, resp)) => reply(200, resp.clone()),
            None => reply(404, json!({"message": "Not Found"})),
        };
    }
    let hit = st
        .writes
        .iter()
        .find(|r| r.0 == method && r.1.0 == base && r.1.1.as_deref() == Some(&query))
        .or_else(|| st.writes.iter().find(|r| r.0 == method && r.1.0 == base && r.1.1.is_none()));
    match hit {
        Some((_, _, status, val)) => reply(*status, val.clone()),
        None => reply(404, json!({"message": "Not Found"})),
    }
}

fn handle_login(st: &mut State, method: &str, base: &str, body: &str) -> Reply {
    if method != "POST" {
        return reply(404, json!({"message": "Not Found"}));
    }
    let Ok(form) = parse_form(body) else {
        return reply(400, json!({"error": "invalid_request"}));
    };
    match base {
        "/login/device/code" => {
            let code = st.mint("fake-device");
            st.scope = form.get("scope").cloned().unwrap_or_default();
            let uri = format!("{}/login/device", st.base_url);
            reply(
                200,
                json!({"device_code": code, "user_code": "ABCD-1234", "verification_uri": uri, "expires_in": 900, "interval": 0}),
            )
        }
        "/login/oauth/access_token" => match form.get("grant_type").map(String::as_str) {
            Some("urn:ietf:params:oauth:grant-type:device_code") if form.contains_key("device_code") => {
                match st.approval {
                    Some((0, uid)) => reply(200, st.issue_pair(uid)),
                    Some((rem, uid)) => {
                        st.approval = Some((rem - 1, uid));
                        reply(200, json!({"error": "authorization_pending", "interval": 0}))
                    }
                    None => reply(200, json!({"error": "authorization_pending", "interval": 0})),
                }
            }
            Some("refresh_token") => match form.get("refresh_token") {
                None => reply(400, json!({"error": "invalid_request"})),
                Some(rt) => match st.refresh_tokens.remove(rt) {
                    Some((uid, old_access)) => {
                        st.access_tokens.remove(&old_access);
                        reply(200, st.issue_pair(uid))
                    }
                    None => reply(
                        200,
                        json!({
                            "error": "bad_refresh_token",
                            "error_description": "The refresh token passed is incorrect or expired.",
                        }),
                    ),
                },
            },
            _ => reply(400, json!({"error": "invalid_request"})),
        },
        _ => reply(404, json!({"message": "Not Found"})),
    }
}

fn reply(status: u16, body: Value) -> Reply {
    (status, Vec::new(), body.to_string())
}
fn to_hdrs(h: &[(&str, &str)]) -> Headers {
    h.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
}
fn add_hdr<R: io::Read>(resp: &mut Response<R>, k: &str, v: &str) {
    if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
        resp.add_header(h);
    }
}
fn find_header(req: &Request, name: &str) -> Option<String> {
    req.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().into())
}
fn parse_pat(raw: &str) -> Pattern {
    raw.split_once('?').map_or((raw.into(), None), |(b, q)| (b.into(), Some(parse_query(q))))
}
fn pat_matches(pat: &Pattern, base: &str, query: &[(String, String)]) -> bool {
    pat.0 == base && pat.1.as_deref().is_none_or(|q| q == query)
}
fn parse_query(q: &str) -> Query {
    let mut pairs: Query = q
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| p.split_once('=').map_or((p.into(), String::new()), |(k, v)| (k.into(), v.into())))
        .collect();
    pairs.sort();
    pairs
}
fn parse_form(body: &str) -> Result<HashMap<String, String>, ()> {
    body.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            Ok((pct_decode(k)?, pct_decode(v)?))
        })
        .collect()
}
fn pct_decode(s: &str) -> Result<String, ()> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                let hi = (b[i + 1] as char).to_digit(16).ok_or(())?;
                let lo = (b[i + 2] as char).to_digit(16).ok_or(())?;
                out.push(((hi << 4) | lo) as u8);
                i += 3;
            }
            b'%' => return Err(()),
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| ())
}
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;
    type Resp = ureq::http::Response<ureq::Body>;

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }
    fn get(a: &ureq::Agent, url: &str, tok: Option<&str>, inm: Option<&str>) -> Resp {
        let mut r = a.get(url);
        if let Some(t) = tok {
            r = r.header("Authorization", format!("Bearer {t}"));
        }
        if let Some(e) = inm {
            r = r.header("If-None-Match", e);
        }
        r.call().unwrap()
    }
    fn form(a: &ureq::Agent, url: &str, kv: &[(&str, &str)]) -> Value {
        let mut r = a.post(url).send_form(kv.iter().copied()).unwrap();
        assert_eq!(r.status(), 200);
        json_of(&mut r)
    }
    fn json_of(r: &mut Resp) -> Value {
        serde_json::from_str(&r.body_mut().read_to_string().unwrap()).unwrap()
    }

    #[test]
    fn etag_304_and_rate_limits() {
        let (gh, a) = (FakeGitHub::start(), agent());
        let tok = gh.add_user(1, "octocat");
        gh.set("/repos/a/b", json!({"id": 42}));
        let url = format!("{}/repos/a/b", gh.url());
        let mut r1 = get(&a, &url, Some(&tok), None);
        assert_eq!(r1.status(), 200);
        let etag = r1.headers().get("ETag").unwrap().to_str().unwrap().to_string();
        assert!(etag.starts_with('"') && etag.ends_with('"'));
        assert_eq!(r1.headers().get("X-RateLimit-Limit").unwrap(), "5000");
        assert_eq!(r1.headers().get("X-RateLimit-Remaining").unwrap(), "4999");
        assert_eq!(r1.headers().get("X-RateLimit-Resource").unwrap(), "core");
        assert!(r1.headers().get("X-RateLimit-Reset").is_some());
        assert_eq!(json_of(&mut r1), json!({"id": 42}));

        let mut r2 = get(&a, &url, Some(&tok), Some(&etag));
        assert_eq!(r2.status(), 304);
        assert_eq!(r2.headers().get("ETag").unwrap().to_str().unwrap(), etag);
        assert_eq!(r2.headers().get("X-RateLimit-Remaining").unwrap(), "4999");
        assert!(r2.body_mut().read_to_string().unwrap().is_empty());
    }

    #[test]
    fn auth_401_and_expire() {
        let (gh, a) = (FakeGitHub::start(), agent());
        let tok = gh.add_user(7, "alice");
        let url = format!("{}/user", gh.url());
        let mut r = get(&a, &url, None, None);
        assert_eq!(r.status(), 401);
        assert_eq!(json_of(&mut r)["message"], "Bad credentials");
        let mut ok = get(&a, &url, Some(&tok), None);
        assert_eq!(ok.status(), 200);
        assert_eq!(json_of(&mut ok)["login"], "alice");
        gh.expire(&tok);
        assert_eq!(get(&a, &url, Some(&tok), None).status(), 401);
    }

    #[test]
    fn pending_then_approved_and_refresh_rotation() {
        let (gh, a) = (FakeGitHub::start(), agent());
        gh.add_user(9, "bob");
        gh.approve_sign_in_after(2, 9);
        let tok_url = format!("{}/login/oauth/access_token", gh.url());
        let dc = form(&a, &format!("{}/login/device/code", gh.url()), &[("client_id", "cid")]);
        assert_eq!(dc["user_code"], "ABCD-1234");
        let code = dc["device_code"].as_str().unwrap();
        let poll = [("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", code)];
        assert_eq!(form(&a, &tok_url, &poll)["error"], "authorization_pending");
        assert_eq!(form(&a, &tok_url, &poll)["error"], "authorization_pending");
        let t1 = form(&a, &tok_url, &poll);
        let (a1, r1) = (t1["access_token"].as_str().unwrap(), t1["refresh_token"].as_str().unwrap());

        let t2 = form(&a, &tok_url, &[("grant_type", "refresh_token"), ("refresh_token", r1)]);
        let a2 = t2["access_token"].as_str().unwrap();
        assert_ne!(a1, a2);
        assert_eq!(get(&a, &format!("{}/user", gh.url()), Some(a1), None).status(), 401);
        assert_eq!(
            form(&a, &tok_url, &[("grant_type", "refresh_token"), ("refresh_token", r1)])["error"],
            "bad_refresh_token"
        );
        let mut me = get(&a, &format!("{}/user", gh.url()), Some(a2), None);
        assert_eq!(json_of(&mut me)["login"], "bob");
    }

    #[test]
    fn fail_next_query_order_offline_writes_and_graphql() {
        let (gh, a) = (FakeGitHub::start(), agent());
        let tok = gh.add_user(3, "carol");
        gh.set("/items?a=1&b=2", json!({"ok": true}));
        gh.set("/any", json!({"wild": true}));
        gh.fail_next("GET", "/items?b=2&a=1", 503, &[("Retry-After", "5")], json!({"message": "down"}));
        gh.on_write("POST", "/repos/a/b/issues", 201, json!({"number": 1}));
        gh.on_graphql("viewer", json!({"data": {"viewer": {"login": "carol"}}}));

        let r1 = get(&a, &format!("{}/items?b=2&a=1", gh.url()), Some(&tok), None);
        assert_eq!(r1.status(), 503);
        assert_eq!(r1.headers().get("Retry-After").unwrap(), "5");
        assert_eq!(
            json_of(&mut get(&a, &format!("{}/items?b=2&a=1", gh.url()), Some(&tok), None)),
            json!({"ok": true})
        );
        assert_eq!(json_of(&mut get(&a, &format!("{}/any?x=9", gh.url()), Some(&tok), None)), json!({"wild": true}));

        let auth = format!("Bearer {tok}");
        let mut w = a.post(format!("{}/repos/a/b/issues", gh.url())).header("Authorization", &auth).send("{}").unwrap();
        assert_eq!(w.status(), 201);
        assert_eq!(json_of(&mut w)["number"], 1);
        assert_eq!(a.delete(format!("{}/nope", gh.url())).header("Authorization", &auth).call().unwrap().status(), 404);
        let mut g = a
            .post(format!("{}/graphql", gh.url()))
            .header("Authorization", &auth)
            .send(r#"{"query":"{ viewer }"}"#)
            .unwrap();
        assert_eq!(json_of(&mut g)["data"]["viewer"]["login"], "carol");
        assert_eq!(
            a.post(format!("{}/graphql", gh.url())).header("Authorization", &auth).send("bad").unwrap().status(),
            400
        );

        gh.set_offline(true);
        assert!(a.get(format!("{}/any", gh.url())).header("Authorization", &auth).call().is_err());
        gh.set_offline(false);
        assert_eq!(get(&a, &format!("{}/any", gh.url()), Some(&tok), None).status(), 200);
        assert!(!gh.requests().is_empty());
        gh.clear_requests();
        assert!(gh.requests().is_empty());
    }
}
