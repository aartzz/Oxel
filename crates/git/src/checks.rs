//! Looks at what is staged before it becomes a commit. It only warns.
//!
//! A secret that was found never leaves this file: a finding has its place and its kind, not its text.

use std::collections::HashMap;
use std::ffi::OsString;

use crate::{BIG, Repo, Result, looks_secret, run::run_git};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    /// `<<<<<<<` and the like.
    ConflictMarks,
    /// Tokens and private keys, by the patterns that their makers publish.
    Secrets,
    /// New files whose name says that they hold passwords or keys, such as `.env`.
    SecretFiles,
    BigFiles,
    LineEnds,
    Todo,
}

impl Check {
    pub const ALL: [Self; 6] =
        [Self::ConflictMarks, Self::Secrets, Self::SecretFiles, Self::BigFiles, Self::LineEnds, Self::Todo];

    /// Looking for TODO is for those who want it.
    pub fn usually_on(self) -> bool {
        self != Self::Todo
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub check: Check,
    pub path: String,
    /// Line in the staged version, from 1.
    pub line: Option<usize>,
    /// The kind of secret, for `Check::Secrets`. Never the secret.
    pub kind: Option<&'static str>,
    /// For `Check::BigFiles`.
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Findings {
    pub list: Vec<Finding>,
    /// How many more there are.
    pub more: usize,
}

/// More than this says nothing new.
const SHOWN: usize = 100;

/// Larger files are taken as binary, so that a huge one isn't read line by line.
const READ_UP_TO: &str = "core.bigFileThreshold=10m";

impl Findings {
    fn add(&mut self, finding: Finding) {
        if self.list.len() < SHOWN {
            self.list.push(finding);
        } else {
            self.more += 1;
        }
    }
}

impl Repo {
    /// Runs `checks` on the staged changes, and only on lines that they add.
    pub fn check_staged(&self, checks: &[Check]) -> Result<Findings> {
        self.check_index(checks, &[])
    }

    /// The same with the environment for another index.
    pub(crate) fn check_index(&self, checks: &[Check], env: &[(&str, OsString)]) -> Result<Findings> {
        let on = |check| checks.contains(&check);
        let mut found = Findings::default();
        if on(Check::BigFiles) || on(Check::SecretFiles) {
            self.check_files(checks, env, &mut found)?;
        }
        if !(on(Check::ConflictMarks) || on(Check::Secrets) || on(Check::LineEnds) || on(Check::Todo)) {
            return Ok(found);
        }
        let args = ["-c", READ_UP_TO, "-c", "core.quotePath=false", "diff", "--cached", "-U0", "--no-color"];
        let more = ["--no-ext-diff", "--no-textconv", "--no-renames", "--diff-filter=AMT", "--submodule=short"];
        let names = ["--src-prefix=a/", "--dst-prefix=b/", "--output-indicator-new=+", "--output-indicator-old=-"];
        let patch = run_git(self.path(), [&args[..], &more, &names].concat(), None, env, true, true)?;
        let ends = read_patch(&patch.stdout, checks, &mut found);
        drop(patch);
        if on(Check::LineEnds) {
            for (path, ends) in ends {
                if ends.became_other() || (ends.first_crlf.is_some() && self.has_both_ends(&path, env)?) {
                    let line = ends.first_crlf;
                    found.add(Finding { check: Check::LineEnds, path, line, kind: None, size: None });
                }
            }
        }
        Ok(found)
    }

    fn check_files(&self, checks: &[Check], env: &[(&str, OsString)], found: &mut Findings) -> Result<()> {
        let args = ["diff", "--cached", "--raw", "-z", "--no-renames", "--no-abbrev", "--diff-filter=AMT"];
        let out = run_git(self.path(), args, None, env, true, true)?.stdout;
        let mut parts = out.split(|b| *b == 0).filter(|part| !part.is_empty());
        let mut files = Vec::new();
        while let (Some(about), Some(path)) = (parts.next(), parts.next()) {
            let about = String::from_utf8_lossy(about).into_owned();
            // ":100644 100644 old new M"
            let words: Vec<&str> = about.split(' ').collect();
            if let [_, mode, _, blob, status] = words[..]
                && mode != "160000"
            {
                files.push((String::from_utf8_lossy(path).into_owned(), blob.to_owned(), status == "A"));
            }
        }
        if checks.contains(&Check::SecretFiles) {
            for (path, ..) in files.iter().filter(|(path, _, new)| *new && looks_secret(path)) {
                let path = path.clone();
                found.add(Finding { check: Check::SecretFiles, path, line: None, kind: None, size: None });
            }
        }
        if checks.contains(&Check::BigFiles) && !files.is_empty() {
            let sizes = self.sizes_of(&files.iter().map(|(_, blob, _)| blob.as_str()).collect::<Vec<_>>())?;
            for (path, blob, _) in files {
                if let Some(size) = sizes.get(&blob).copied().filter(|size| *size > BIG) {
                    found.add(Finding { check: Check::BigFiles, path, line: None, kind: None, size: Some(size) });
                }
            }
        }
        Ok(())
    }

    fn sizes_of(&self, blobs: &[&str]) -> Result<HashMap<String, u64>> {
        let mut sizes = HashMap::new();
        // In parts that fit into a pipe: git answers while it still reads, and two full pipes would wait for each other.
        for part in blobs.chunks(200) {
            let ask = part.join("\n") + "\n";
            let args = ["cat-file", "--batch-check=%(objectname) %(objectsize)"];
            let out = run_git(self.path(), args, Some(ask.as_bytes()), &[], true, true)?.stdout_string();
            let read =
                |line: &str| line.split_once(' ').and_then(|(id, size)| Some((id.to_owned(), size.parse().ok()?)));
            sizes.extend(out.lines().filter_map(read));
        }
        Ok(sizes)
    }

    fn has_both_ends(&self, path: &str, env: &[(&str, OsString)]) -> Result<bool> {
        let args = ["--literal-pathspecs", "ls-files", "--eol", "--cached", "--", path];
        let out = run_git(self.path(), args, None, env, true, true)?;
        Ok(out.stdout.starts_with(b"i/mixed"))
    }
}

/// How the lines end that a change to a file adds and removes.
#[derive(Debug, Default)]
struct Ends {
    first_crlf: Option<usize>,
    added_lf: usize,
    removed_crlf: usize,
    removed_lf: usize,
}

impl Ends {
    /// Every removed line ended in one way, and an added one ends in the other.
    fn became_other(&self) -> bool {
        let was_lf = self.removed_lf > 0 && self.removed_crlf == 0;
        let was_crlf = self.removed_crlf > 0 && self.removed_lf == 0;
        (was_lf && self.first_crlf.is_some()) || (was_crlf && self.added_lf > 0)
    }
}

/// Goes through a patch without context lines. Returns the files whose line ends need a second look.
fn read_patch(patch: &[u8], checks: &[Check], found: &mut Findings) -> Vec<(String, Ends)> {
    let on = |check| checks.contains(&check);
    let mut files: Vec<(String, Ends)> = Vec::new();
    let (mut removed, mut added, mut line) = (0usize, 0usize, 0usize);
    let mut marks_seen = false;
    // Lines come in two blocks, the removed ones first. The last one of a block may have no end at all.
    let mut lines = patch.split(|b| *b == b'\n').peekable();
    while let Some(raw) = lines.next() {
        if removed == 0 && added == 0 {
            if let Some(name) = raw.strip_prefix(b"+++ ") {
                files.push((path_of(name), Ends::default()));
                marks_seen = false;
            } else if raw.starts_with(b"@@ ") {
                (removed, line, added) = hunk(raw);
            }
            continue;
        }
        let Some((path, ends)) = files.last_mut() else { continue };
        let has_end = !lines.peek().is_some_and(|next| next.starts_with(b"\\"));
        let crlf = raw.ends_with(b"\r");
        match raw.first() {
            Some(b'-') if removed > 0 => {
                removed -= 1;
                if has_end {
                    *(if crlf { &mut ends.removed_crlf } else { &mut ends.removed_lf }) += 1;
                }
            }
            Some(b'+') if added > 0 => {
                added -= 1;
                let text = &raw[1..];
                let mut add = |check, kind| {
                    found.add(Finding { check, path: path.clone(), line: Some(line), kind, size: None });
                };
                if on(Check::ConflictMarks) && !marks_seen && is_conflict_mark(text) {
                    marks_seen = true;
                    add(Check::ConflictMarks, None);
                }
                if on(Check::Secrets)
                    && let Some(kind) = secret_kind(text)
                {
                    add(Check::Secrets, Some(kind));
                }
                if on(Check::Todo) && has_todo(text) {
                    add(Check::Todo, None);
                }
                if crlf {
                    ends.first_crlf.get_or_insert(line);
                } else if has_end {
                    ends.added_lf += 1;
                }
                line += 1;
            }
            // "\ No newline at end of file"
            _ => {}
        }
    }
    files
}

/// Lines removed, first new line and lines added, from `@@ -1,2 +3,4 @@`.
fn hunk(raw: &[u8]) -> (usize, usize, usize) {
    let text = String::from_utf8_lossy(raw);
    let mut words = text.split(' ').skip(1);
    let mut read = |sign: char| {
        let word = words.next().and_then(|w| w.strip_prefix(sign)).unwrap_or("0,0");
        let (start, count) = word.split_once(',').unwrap_or((word, "1"));
        (start.parse().unwrap_or(0), count.parse().unwrap_or(0))
    };
    let (_, removed) = read('-');
    let (start, added) = read('+');
    (removed, start, added)
}

/// The path after `+++ `. Git puts quotes around names with special characters, and a tab after names with spaces.
fn path_of(name: &[u8]) -> String {
    let name = name.strip_suffix(b"\t").unwrap_or(name);
    let Some(inner) = name.strip_prefix(b"\"").and_then(|n| n.strip_suffix(b"\"")) else {
        return String::from_utf8_lossy(name.strip_prefix(b"b/").unwrap_or(name)).into_owned();
    };
    let mut out = Vec::new();
    let mut bytes = inner.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b't') => out.push(b'\t'),
            Some(b'r') => out.push(b'\r'),
            Some(b'a') => out.push(7),
            Some(b'b') => out.push(8),
            Some(b'v') => out.push(11),
            Some(b'f') => out.push(12),
            Some(first @ b'0'..=b'7') => {
                let digits = [Some(first), bytes.next(), bytes.next()];
                let value = digits.iter().flatten().fold(0u32, |sum, d| sum * 8 + u32::from(d.wrapping_sub(b'0')));
                out.push(value as u8);
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(out.strip_prefix(b"b/").unwrap_or(&out)).into_owned()
}

/// `=======` alone isn't one: it underlines headings.
fn is_conflict_mark(text: &[u8]) -> bool {
    [&b"<<<<<<< "[..], b">>>>>>> ", b"||||||| "].iter().any(|mark| text.starts_with(mark))
}

fn has_todo(text: &[u8]) -> bool {
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    text.split(|b| !word(b)).any(|w| w == b"TODO" || w == b"FIXME")
}

/// What a secret is made of after its first letters.
#[derive(Clone, Copy)]
enum Of {
    Letters,
    /// Letters, digits, `-` and `_`.
    Dashed,
    Capitals,
    Hex,
}

impl Of {
    fn has(self, b: u8) -> bool {
        match self {
            Self::Letters => b.is_ascii_alphanumeric(),
            Self::Dashed => b.is_ascii_alphanumeric() || b == b'-' || b == b'_',
            Self::Capitals => b.is_ascii_uppercase() || b.is_ascii_digit(),
            Self::Hex => b.is_ascii_hexdigit(),
        }
    }
}

/// How it starts, what follows, at least how much of it, and its name.
const SECRETS: [(&str, Of, usize, &str); 33] = [
    ("ghp_", Of::Letters, 36, "GitHub personal access token"),
    ("github_pat_", Of::Dashed, 60, "GitHub personal access token"),
    ("gho_", Of::Letters, 36, "GitHub OAuth token"),
    ("ghu_", Of::Letters, 36, "GitHub App user token"),
    ("ghs_", Of::Letters, 36, "GitHub App installation token"),
    ("ghr_", Of::Letters, 36, "GitHub refresh token"),
    ("glpat-", Of::Dashed, 20, "GitLab access token"),
    ("AKIA", Of::Capitals, 16, "AWS access key"),
    ("ASIA", Of::Capitals, 16, "AWS temporary access key"),
    ("AIza", Of::Dashed, 35, "Google API key"),
    ("GOCSPX-", Of::Dashed, 28, "Google OAuth client secret"),
    ("xoxb-", Of::Dashed, 24, "Slack bot token"),
    ("xoxp-", Of::Dashed, 24, "Slack user token"),
    ("xoxa-", Of::Dashed, 24, "Slack app token"),
    ("xapp-", Of::Dashed, 24, "Slack app token"),
    ("sk_live_", Of::Letters, 24, "Stripe secret key"),
    ("rk_live_", Of::Letters, 24, "Stripe restricted key"),
    ("sk-ant-", Of::Dashed, 80, "Anthropic API key"),
    ("sk-proj-", Of::Dashed, 40, "OpenAI API key"),
    ("sk-svcacct-", Of::Dashed, 40, "OpenAI API key"),
    ("npm_", Of::Letters, 36, "npm access token"),
    ("pypi-AgE", Of::Dashed, 50, "PyPI token"),
    ("rubygems_", Of::Hex, 48, "RubyGems API key"),
    ("cio", Of::Letters, 32, "crates.io token"),
    ("dckr_pat_", Of::Dashed, 27, "Docker access token"),
    ("dop_v1_", Of::Hex, 64, "DigitalOcean token"),
    ("hf_", Of::Letters, 34, "Hugging Face token"),
    ("shpat_", Of::Hex, 32, "Shopify access token"),
    ("shpss_", Of::Hex, 32, "Shopify shared secret"),
    ("lin_api_", Of::Letters, 40, "Linear API key"),
    ("dapi", Of::Hex, 32, "Databricks token"),
    ("hvs.", Of::Dashed, 90, "Vault token"),
    ("hooks.slack.com/services/T", Of::Letters, 8, "Slack webhook address"),
];

/// The kind of the first secret in a line.
fn secret_kind(text: &[u8]) -> Option<&'static str> {
    if is_private_key(text) {
        return Some("Private key");
    }
    SECRETS.iter().find_map(|&(start, of, least, kind)| {
        let start = start.as_bytes();
        (0..text.len().saturating_sub(start.len())).find_map(|at| {
            if text[at] != start[0] || !text[at..].starts_with(start) {
                return None;
            }
            // In the middle of a longer word it's something else, such as base64.
            let inside = at > 0 && (text[at - 1].is_ascii_alphanumeric() || matches!(text[at - 1], b'_' | b'+'));
            let rest = &text[at + start.len()..];
            let body = &rest[..rest.iter().position(|b| !of.has(*b)).unwrap_or(rest.len())];
            // These have one length. Longer ones are something else.
            let exact = matches!(of, Of::Capitals | Of::Hex) || kind == "crates.io token";
            let fits = if exact { body.len() == least } else { body.len() >= least };
            let ends = !exact || !rest.get(body.len()).is_some_and(|b| b.is_ascii_alphanumeric());
            (!inside && fits && ends && !is_example(body, least)).then_some(kind)
        })
    })
}

fn is_private_key(text: &[u8]) -> bool {
    let text = String::from_utf8_lossy(text);
    text.split_once("-----BEGIN ").is_some_and(|(_, rest)| {
        rest.split_once("-----")
            .is_some_and(|(name, _)| name.ends_with("PRIVATE KEY") || name == "PGP PRIVATE KEY BLOCK")
    })
}

/// `xxxxxxxx`, `AKIA...EXAMPLE` and the like stand in documentation.
fn is_example(body: &[u8], least: usize) -> bool {
    let mut seen = [false; 256];
    body.iter().for_each(|b| seen[usize::from(*b)] = true);
    let kinds = seen.iter().filter(|s| **s).count();
    kinds < 6.min(least) || body.to_ascii_uppercase().windows(7).any(|part| part == b"EXAMPLE")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made here from parts, so that no line of this file looks like a secret itself.
    fn body(of: Of, len: usize) -> String {
        let all: Vec<char> =
            (b'0'..=b'z').filter(|b| of.has(*b) && b.is_ascii_alphanumeric()).map(char::from).collect();
        (0..len).map(|n| all[(n * 7 + 3) % all.len()]).collect()
    }

    #[test]
    fn every_kind_of_secret_is_found_and_only_as_a_whole() {
        for (start, of, least, kind) in SECRETS {
            let secret = format!("{start}{}", body(of, least));
            assert_eq!(secret_kind(format!("key = \"{secret}\"").as_bytes()), Some(kind), "{kind}");
            assert_eq!(secret_kind(secret.as_bytes()), Some(kind), "{kind}");
            let short = &secret[..secret.len() - 1];
            assert_eq!(secret_kind(format!("key = \"{short}\"").as_bytes()), None, "{kind}, too short");
            assert_eq!(secret_kind(format!("abc{secret}").as_bytes()), None, "{kind}, inside a word");
            let stars = format!("{start}{}", "x".repeat(least));
            assert_eq!(secret_kind(stars.as_bytes()), None, "{kind}, an example");
        }
    }

    #[test]
    fn private_keys_but_not_public_ones() {
        let line = |name: &str| format!("-----{} {name}-----", "BEGIN");
        for name in ["PRIVATE KEY", "RSA PRIVATE KEY", "OPENSSH PRIVATE KEY", "PGP PRIVATE KEY BLOCK"] {
            assert_eq!(secret_kind(line(name).as_bytes()), Some("Private key"), "{name}");
        }
        for name in ["PUBLIC KEY", "CERTIFICATE", "PGP PUBLIC KEY BLOCK"] {
            assert_eq!(secret_kind(line(name).as_bytes()), None, "{name}");
        }
        assert_eq!(secret_kind(b"skill-antenna, the_ghp_word, npm_install"), None);
    }

    #[test]
    fn names_as_git_writes_them() {
        assert_eq!(path_of(b"b/src/a.rs"), "src/a.rs");
        assert_eq!(path_of(b"b/with space.txt\t"), "with space.txt");
        assert_eq!(path_of(br#""b/a\tb\"c\303\251""#), "a\tb\"c\u{e9}");
    }

    #[test]
    fn a_line_that_looks_like_a_header_is_still_a_line() {
        let patch = b"--- a/x\n+++ b/x\n@@ -1 +1,3 @@\n--- old\n+++ b/y\n+<<<<<<< HEAD\n+TODO: z\n--- a/z\n+++ b/z\n@@ -0,0 +5 @@\n+FIXME\n";
        let mut found = Findings::default();
        let files = read_patch(patch, &Check::ALL, &mut found);
        assert_eq!(files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["x", "z"]);
        let places: Vec<_> = found.list.iter().map(|f| (f.check, f.path.as_str(), f.line)).collect();
        assert_eq!(
            places,
            [(Check::ConflictMarks, "x", Some(2)), (Check::Todo, "x", Some(3)), (Check::Todo, "z", Some(5)),]
        );
    }
}
