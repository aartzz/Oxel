//! `gh api`: one request to GitHub, sent by gh.

use std::time::Duration;

use crate::{Gh, GhError, Output, PATIENCE};

/// A request. Its path starts with a slash, or is `graphql`.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<&'a str>,
}

/// GitHub's answer, whatever its status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Without this flag gh changes logs that have colors in them. Older versions don't know it.
const AS_IT_IS: &str = "--allow-escape-sequences";

impl Gh {
    pub fn api(&self, call: &Call<'_>, login: &str) -> Result<Answer, GhError> {
        let mut body = vec![];
        let answer = self.api_into(call, login, PATIENCE, &mut |piece| {
            body.extend_from_slice(piece);
            Ok(())
        })?;
        Ok(if (200..300).contains(&answer.status) { Answer { body, ..answer } } else { answer })
    }

    /// Hands over the body piece by piece as it arrives. Only a refusal has it in the answer.
    pub fn api_into(
        &self,
        call: &Call<'_>,
        login: &str,
        patience: Duration,
        each: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<Answer, GhError> {
        let headers: Vec<String> = call.headers.iter().map(|(name, value)| format!("{name}: {value}")).collect();
        let path = plain(call.path);
        if path.starts_with('-') {
            return Err(GhError::Failed(format!("invalid API path: {path}")));
        }
        let mut args = vec!["api", "-i", "-X", call.method, AS_IT_IS];
        for header in &headers {
            args.extend(["-H", header]);
        }
        if call.body.is_some() {
            args.extend(["--input", "-"]);
        }
        args.push(&path);
        let stdin = call.body.map(str::as_bytes);
        self.check(&args, stdin)?;
        let token = self.token(login)?;
        let mut run = |args: &[&str]| -> Result<(Option<Answer>, Output), GhError> {
            // The head comes first, and may arrive in several pieces.
            let (mut start, mut answer): (Vec<u8>, Option<Answer>) = (vec![], None);
            let mut take = |answer: &mut Answer, piece: &[u8]| {
                if (200..300).contains(&answer.status) {
                    return each(piece);
                }
                answer.body.extend_from_slice(piece);
                Ok(())
            };
            let end =
                self.start(args, stdin, token.as_deref())?.each(
                    patience,
                    &|| true,
                    &mut |piece| match &mut answer {
                        Some(answer) => take(answer, piece),
                        None => {
                            start.extend_from_slice(piece);
                            let Some((mut head, at)) = head(&start) else { return Ok(()) };
                            let result = take(&mut head, &start[at..]);
                            answer = Some(head);
                            result
                        }
                    },
                )?;
            Ok((answer, end))
        };
        let (mut answer, mut end) = run(&args)?;
        // gh reads its flags before it asks GitHub, so nothing was sent yet.
        if answer.is_none() && end.stderr.starts_with("unknown flag") {
            args.retain(|arg| *arg != AS_IT_IS);
            (answer, end) = run(&args)?;
        }
        match answer {
            Some(answer) if answer.status == 401 => Err(GhError::NotSignedIn(login.into())),
            Some(answer) => Ok(answer),
            // Its code for "not signed in".
            None if end.code == Some(4) => Err(GhError::NotSignedIn(login.into())),
            None => Err(end.why()),
        }
    }
}

/// gh puts the current repository in place of `{owner}`, `:repo` and the like.
fn plain(path: &str) -> String {
    path.replace(':', "%3A").replace('{', "%7B").replace('}', "%7D")
}

/// Status and headers as `gh api -i` prints them, and where the body starts.
fn head(text: &[u8]) -> Option<(Answer, usize)> {
    let end = text.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&text[..end]);
    let mut lines = head.lines();
    let status = lines.next()?.strip_prefix("HTTP/")?.split(' ').nth(1)?.parse().ok()?;
    let headers = lines.filter_map(|line| line.split_once(':'));
    let headers = headers.map(|(name, value)| (name.to_string(), value.trim().to_string())).collect();
    Some((Answer { status, headers, body: vec![] }, end + 4))
}

/// Whether a command could change something on GitHub. One that isn't known here counts as if it
/// did, because this decides what read-only mode lets through.
pub fn changes(args: &[&str], stdin: Option<&[u8]>) -> bool {
    match args {
        ["--version"] | ["auth", "status" | "token", ..] | ["config", "get", ..] => false,
        ["agent-task", "view" | "list", ..] => false,
        ["attestation", "verify", ..] | ["release", "verify" | "verify-asset", ..] => false,
        ["codespace", "ports", "-c", _, "--json", _] => false,
        ["api", rest @ ..] => request_changes(rest, stdin),
        _ => true,
    }
}

fn request_changes(args: &[&str], stdin: Option<&[u8]>) -> bool {
    let (mut method, mut body, mut path, mut non_stdin_input, mut positional_only) = (None, false, "", false, false);
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        if positional_only {
            if path.is_empty() {
                path = arg;
                continue;
            }
            return true;
        }
        if arg == "--" {
            positional_only = true;
            continue;
        }
        let (name, given) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg, None),
        };
        match name {
            "-X" | "--method" => method = given.or_else(|| args.next()),
            "--input" => {
                body = true;
                if given.or_else(|| args.next()) != Some("-") {
                    non_stdin_input = true;
                }
            }
            "-f" | "-F" | "--field" | "--raw-field" => {
                body = true;
                given.or_else(|| args.next());
            }
            "-H" | "--header" | "-q" | "--jq" => _ = given.or_else(|| args.next()),
            "-i" | "--include" | "--paginate" | "--slurp" | AS_IT_IS => {}
            name if name.starts_with('-') => return true,
            _ if path.is_empty() => path = arg,
            _ => return true,
        }
    }
    match method {
        Some("GET" | "HEAD") => false,
        None if !body => false,
        // Every query is a POST too.
        None | Some("POST") if path.trim_start_matches('/') == "graphql" => {
            non_stdin_input || !stdin.is_some_and(only_asks)
        }
        // Shows Markdown as GitHub would, and saves nothing.
        None | Some("POST") if path.trim_start_matches('/') == "markdown" => false,
        _ => true,
    }
}

fn only_asks(body: &[u8]) -> bool {
    let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    body["query"].as_str().is_some_and(|query| {
        let query = query.trim_start();
        (query.starts_with("query") || query.starts_with('{'))
            && !query.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == "mutation")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_head_of_an_answer() {
        // The first line of gh ends differently from the rest.
        let text = b"HTTP/2.0 200 OK\nEtag: W/\"a\"\r\nLink: <https://x/?page=2>; rel=\"next\"\r\n\r\n[1]";
        let (answer, at) = head(text).unwrap();
        assert_eq!((answer.status, &text[at..]), (200, &b"[1]"[..]));
        assert_eq!(answer.headers[0], ("Etag".into(), "W/\"a\"".into()));
        assert!(answer.headers[1].1.ends_with("rel=\"next\""));
        assert_eq!(head(b"HTTP/2.0 200 OK\nEtag: a\r\n"), None);
        assert_eq!(head(b"something else\r\n\r\n"), None);
    }

    #[test]
    fn a_path_is_never_filled_in() {
        assert_eq!(plain("/repos/o/r/compare/a:repo...b?q={owner}"), "/repos/o/r/compare/a%3Arepo...b?q=%7Bowner%7D");
    }

    #[test]
    fn knows_what_changes_something() {
        let ask = |query: &str| serde_json::json!({ "query": query }).to_string().into_bytes();
        for args in [
            &["--version"][..],
            &["auth", "status", "--json", "hosts"],
            &["api", "-i", "/user"],
            &["api", "-X", "GET", "/user", "-H", "Accept: x"],
            &["api", "--method=GET", "/search/issues", "-f", "q=x"],
        ] {
            assert!(!changes(args, None), "{args:?}");
        }
        for args in [
            &["issue", "comment", "1", "--body=x"][..],
            &["something", "new"],
            // Makes a subscription.
            &["event", "listen", "--follow"],
            &["api", "-X", "DELETE", "/repos/o/r"],
            &["api", "-XDELETE", "/repos/o/r"],
            &["api", "--method=PUT", "/user/starred/o/r"],
            &["api", "/repos/o/r/issues", "-f", "title=x"],
            &["api", "/repos/o/r/issues", "--input=-"],
            &["api", "graphql", "-f", "query=query { viewer { login } }"],
            &["auth", "refresh"],
            &[],
        ] {
            assert!(changes(args, None), "{args:?}");
        }
        let graph = ["api", "-i", "-X", "POST", "--input", "-", "graphql"];
        assert!(!changes(&graph, Some(&ask("query A { viewer { login } }"))));
        assert!(!changes(&graph, Some(&ask(" { viewer { login } }"))));
        assert!(changes(&graph, Some(&ask("mutation { x }"))));
        assert!(changes(&graph, Some(&ask("query A { x } mutation B { x }"))));
        assert!(changes(&graph, Some(b"not json")));
        assert!(changes(&["api", "-X", "POST", "--input", "-", "/repos/o/r/issues"], Some(&ask("query { x }"))));
        assert!(!changes(&["api", "-X", "POST", "--input", "-", "/markdown"], Some(b"{}")));
    }
}
