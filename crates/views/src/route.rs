//! Places in the app, and the github.com addresses they stand for.

use serde::{Deserialize, Serialize};
use ui::Octicon;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Route {
    Inbox,
    /// GitHub search text, such as `is:open author:@me`.
    Pulls(String),
    Issues(String),
    Pull {
        repo: String,
        number: u64,
    },
    Issue {
        repo: String,
        number: u64,
    },
    Settings,
}

/// A page as seen by one account.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    pub account: u64,
    pub route: Route,
}

pub const MY_PULLS: &str = "is:open author:@me";
pub const MY_ISSUES: &str = "is:open assignee:@me";

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        match (first, tail) {
            (b'+', _) => bytes.push(b' '),
            (b'%', [a, b, after @ ..]) => {
                match std::str::from_utf8(&[*a, *b]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => (bytes.push(byte), rest = after).0,
                    None => bytes.push(b'%'),
                }
            }
            (b, _) => bytes.push(*b),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Route {
    pub fn url(&self) -> String {
        let at = "https://github.com";
        match self {
            Self::Inbox => format!("{at}/notifications"),
            Self::Pulls(q) => format!("{at}/pulls?q={}", encode(q)),
            Self::Issues(q) => format!("{at}/issues?q={}", encode(q)),
            Self::Pull { repo, number } => format!("{at}/{repo}/pull/{number}"),
            Self::Issue { repo, number } => format!("{at}/{repo}/issues/{number}"),
            Self::Settings => format!("{at}/settings"),
        }
    }

    /// The page for a github.com address, if Oxel can show it.
    pub fn from_url(url: &str) -> Option<Self> {
        let rest = url.trim().strip_prefix("https://").or(url.trim().strip_prefix("http://")).unwrap_or(url.trim());
        let rest = rest.strip_prefix("www.").unwrap_or(rest).strip_prefix("github.com")?;
        let (path, query) = rest.split('#').next()?.split_once('?').unwrap_or((rest.split('#').next()?, ""));
        let q = query.split('&').find_map(|p| p.strip_prefix("q=")).map(decode);
        let parts: Vec<_> = path.split('/').filter(|p| !p.is_empty()).collect();
        match parts[..] {
            ["notifications"] => Some(Self::Inbox),
            ["pulls"] => Some(Self::Pulls(q.unwrap_or(MY_PULLS.into()))),
            ["issues"] => Some(Self::Issues(q.unwrap_or(MY_ISSUES.into()))),
            [owner, repo, "pull", number, ..] => {
                Some(Self::Pull { repo: format!("{owner}/{repo}"), number: number.parse().ok()? })
            }
            [owner, repo, "issues", number] => {
                Some(Self::Issue { repo: format!("{owner}/{repo}"), number: number.parse().ok()? })
            }
            [owner, repo, kind @ ("pulls" | "issues")] => {
                let q = format!("repo:{owner}/{repo} {}", q.unwrap_or("is:open".into()));
                Some(if kind == "pulls" { Self::Pulls(q) } else { Self::Issues(q) })
            }
            _ => None,
        }
    }

    pub fn icon(&self) -> Octicon {
        match self {
            Self::Inbox => Octicon::Inbox,
            Self::Pulls(_) | Self::Pull { .. } => Octicon::GitPullRequest,
            Self::Issues(_) | Self::Issue { .. } => Octicon::IssueOpened,
            Self::Settings => Octicon::Gear,
        }
    }

    /// Shown on the tab until the page knows better.
    pub fn title(&self) -> String {
        match self {
            Self::Inbox => "Inbox".into(),
            Self::Pulls(_) => "Pull requests".into(),
            Self::Issues(_) => "Issues".into(),
            Self::Settings => "Settings".into(),
            Self::Pull { repo, number } | Self::Issue { repo, number } => {
                format!("{} #{number}", repo.split('/').next_back().unwrap_or(repo))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_round_trip() {
        let repo = || "rust-lang/rust".to_string();
        for route in [
            Route::Inbox,
            Route::Pulls("is:open label:\"good first\" ä".into()),
            Route::Issues("a+b 100%".into()),
            Route::Pull { repo: repo(), number: 5 },
            Route::Issue { repo: repo(), number: 6 },
        ] {
            assert_eq!(Route::from_url(&route.url()), Some(route));
        }
    }

    #[test]
    fn understands_what_people_paste() {
        let pull = Some(Route::Pull { repo: "o/r".into(), number: 5 });
        for url in [
            "github.com/o/r/pull/5",
            "https://www.github.com/o/r/pull/5/files#diff-1",
            " http://github.com/o/r/pull/5?w=1 ",
        ] {
            assert_eq!(Route::from_url(url), pull, "{url}");
        }
        assert_eq!(Route::from_url("https://github.com/o/r/issues"), Some(Route::Issues("repo:o/r is:open".into())));
        for url in [
            "https://example.com/o/r/pull/5",
            "https://github.com.evil.io/o/r/pull/5",
            "github.com/o/r/pull/x",
            "",
            "%",
        ] {
            assert_eq!(Route::from_url(url), None, "{url}");
        }
    }
}
