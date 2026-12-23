//! Places in the app, and the github.com addresses they stand for.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sync::{code::encode_path, wants::encode};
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
    NewIssue(String),
    NewPull {
        repo: String,
        range: String,
    },
    Repo(String),
    /// A folder or file at a ref (`rev == ""` means the default branch).
    Code {
        repo: String,
        rev: String,
        path: String,
    },
    Blame {
        repo: String,
        rev: String,
        path: String,
    },
    Commits {
        repo: String,
        rev: String,
        path: String,
    },
    Commit {
        repo: String,
        sha: String,
    },
    Branches(String),
    Tags(String),
    Releases(String),
    Compare {
        repo: String,
        range: String,
    },
    CodeSearch {
        repo: Option<String>,
        query: String,
    },
    /// Lines of a file, counted from 1.
    Lines {
        repo: String,
        rev: String,
        path: String,
        from: usize,
        to: usize,
    },
    /// Workflow runs. `workflow` is a file name such as `ci.yml`, or empty for all of them.
    Actions {
        repo: String,
        workflow: String,
        /// GitHub's filter text, such as `branch:main is:failure`.
        query: String,
    },
    Run {
        repo: String,
        id: u64,
        /// An earlier attempt. `None` is the last one.
        attempt: Option<u64>,
        job: Option<u64>,
    },
    Clones,
    Local {
        path: PathBuf,
    },
    Settings,
}

/// First path segments reserved by github.com (not repository owners).
const RESERVED_OWNERS: &[&str] = &[
    "settings",
    "orgs",
    "notifications",
    "marketplace",
    "topics",
    "explore",
    "sponsors",
    "features",
    "login",
    "about",
    "collections",
    "trending",
    "stars",
    "new",
    "organizations",
    "users",
    "codespaces",
    "apps",
    "search",
    "enterprise",
    "pricing",
    "customer-stories",
    "security",
    "site",
    "contact",
];

fn is_reserved_owner(owner: &str) -> bool {
    RESERVED_OWNERS.iter().any(|r| r.eq_ignore_ascii_case(owner))
}

/// A page as seen by one account.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    pub account: u64,
    pub route: Route,
}

pub const MY_PULLS: &str = "is:open author:@me";
pub const MY_ISSUES: &str = "is:open assignee:@me";

/// In names a `+` is just a plus. It stands for a space only after the `?`.
fn decode_name(text: &str) -> String {
    decode(&text.replace('+', "%2B"))
}

fn decode_path(parts: &[&str]) -> String {
    parts.iter().map(|s| decode_name(s)).collect::<Vec<_>>().join("/")
}

fn rev_and_path(rev: &str, path: &str) -> String {
    let rev = if rev.is_empty() { "HEAD" } else { rev };
    let slash = if path.is_empty() { "" } else { "/" };
    format!("{}{slash}{}", encode_path(rev), encode_path(path))
}

/// The lines in `L10`, `L10-L20` or `L10C3-L20C9`, counted from 1.
pub fn line_range(fragment: &str) -> Option<(usize, usize)> {
    let line = |text: &str| {
        let digits = text.trim_start_matches(['L', 'l']);
        let digits = digits.split(['C', 'c']).next().unwrap_or_default();
        digits.parse::<usize>().ok().filter(|n| *n > 0)
    };
    let fragment = fragment.trim_start_matches('#');
    if !fragment.starts_with(['L', 'l']) {
        return None;
    }
    let (from, to) = fragment.split_once('-').unwrap_or((fragment, fragment));
    let (from, to) = (line(from)?, line(to)?);
    Some((from.min(to), from.max(to)))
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
            Self::NewIssue(repo) => format!("{at}/{repo}/issues/new"),
            Self::NewPull { repo, range } => {
                if range.is_empty() {
                    format!("{at}/{repo}/compare?expand=1")
                } else {
                    format!("{at}/{repo}/compare/{}?expand=1", encode_path(range))
                }
            }
            Self::Repo(repo) => format!("{at}/{repo}"),
            Self::Code { repo, rev, path } => match (rev.is_empty(), path.is_empty()) {
                (true, true) => format!("{at}/{repo}"),
                (_, _) => format!("{at}/{repo}/tree/{}", rev_and_path(rev, path)),
            },
            Self::Lines { repo, rev, path, from, to } => {
                let end = if from == to { String::new() } else { format!("-L{to}") };
                format!("{at}/{repo}/blob/{}#L{from}{end}", rev_and_path(rev, path))
            }
            Self::Blame { repo, rev, path } => format!("{at}/{repo}/blame/{}", rev_and_path(rev, path)),
            Self::Commits { repo, rev, path } => match (rev.is_empty(), path.is_empty()) {
                (true, true) => format!("{at}/{repo}/commits"),
                (_, _) => format!("{at}/{repo}/commits/{}", rev_and_path(rev, path)),
            },
            Self::Commit { repo, sha } => format!("{at}/{repo}/commit/{sha}"),
            Self::Branches(repo) => format!("{at}/{repo}/branches"),
            Self::Tags(repo) => format!("{at}/{repo}/tags"),
            Self::Releases(repo) => format!("{at}/{repo}/releases"),
            Self::Compare { repo, range } => {
                if range.is_empty() {
                    format!("{at}/{repo}/compare")
                } else {
                    format!("{at}/{repo}/compare/{}", encode_path(range))
                }
            }
            Self::CodeSearch { repo: None, query } => format!("{at}/search?type=code&q={}", encode(query)),
            Self::CodeSearch { repo: Some(repo), query } => format!("{at}/{repo}/search?type=code&q={}", encode(query)),
            Self::Actions { repo, workflow, query } => {
                let mut url = format!("{at}/{repo}/actions");
                if !workflow.is_empty() {
                    url.push_str(&format!("/workflows/{}", encode_path(workflow)));
                }
                if !query.is_empty() {
                    url.push_str(&format!("?query={}", encode(query)));
                }
                url
            }
            // The address of a job doesn't name the attempt it belongs to.
            Self::Run { repo, id, job: Some(job), .. } => format!("{at}/{repo}/actions/runs/{id}/job/{job}"),
            Self::Run { repo, id, attempt: Some(n), .. } => format!("{at}/{repo}/actions/runs/{id}/attempts/{n}"),
            Self::Run { repo, id, .. } => format!("{at}/{repo}/actions/runs/{id}"),
            Self::Clones | Self::Local { .. } => at.into(),
            Self::Settings => format!("{at}/settings"),
        }
    }

    /// The repository this page browses. Issues and pull requests are places of their own.
    pub fn browses(&self) -> Option<&str> {
        match self {
            Self::Repo(repo) | Self::Branches(repo) | Self::Tags(repo) | Self::Releases(repo) => Some(repo),
            Self::Code { repo, .. }
            | Self::Lines { repo, .. }
            | Self::Blame { repo, .. }
            | Self::Commits { repo, .. }
            | Self::Commit { repo, .. }
            | Self::Actions { repo, .. }
            | Self::Run { repo, .. }
            | Self::Compare { repo, .. } => Some(repo),
            Self::CodeSearch { repo, .. } => repo.as_deref(),
            _ => None,
        }
    }

    /// The page for a github.com address, if Oxel can show it.
    pub fn from_url(url: &str) -> Option<Self> {
        let rest = url.trim().strip_prefix("https://").or(url.trim().strip_prefix("http://")).unwrap_or(url.trim());
        let rest = rest.strip_prefix("www.").unwrap_or(rest).strip_prefix("github.com")?;
        let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let param = |name: &str| {
            let prefix = format!("{name}=");
            query.split('&').find_map(|p| p.strip_prefix(&prefix)).map(decode)
        };
        let q = param("q");
        let kind_param = param("type");
        let expand = param("expand").as_deref() == Some("1");
        let parts: Vec<_> = path.split('/').filter(|p| !p.is_empty()).collect();
        match parts[..] {
            ["notifications"] => Some(Self::Inbox),
            ["pulls"] => Some(Self::Pulls(q.unwrap_or(MY_PULLS.into()))),
            ["issues"] => Some(Self::Issues(q.unwrap_or(MY_ISSUES.into()))),
            ["search"] if kind_param.as_deref() == Some("code") => {
                Some(Self::CodeSearch { repo: None, query: q.unwrap_or_default() })
            }
            [owner, ..] if is_reserved_owner(owner) => None,
            [owner, repo] => Some(Self::Repo(format!("{owner}/{repo}"))),
            [owner, repo, "pull", number, ..] => {
                Some(Self::Pull { repo: format!("{owner}/{repo}"), number: number.parse().ok()? })
            }
            [owner, repo, "issues", "new"] => Some(Self::NewIssue(format!("{owner}/{repo}"))),
            [owner, repo, "issues", number] => {
                Some(Self::Issue { repo: format!("{owner}/{repo}"), number: number.parse().ok()? })
            }
            [owner, repo, kind @ ("pulls" | "issues")] => {
                let q = format!("repo:{owner}/{repo} {}", q.unwrap_or("is:open".into()));
                Some(if kind == "pulls" { Self::Pulls(q) } else { Self::Issues(q) })
            }
            [owner, repo, "tree" | "blob", rev, ref rest @ ..] => {
                let (repo, rev, path) = (format!("{owner}/{repo}"), decode_name(rev), decode_path(rest));
                Some(match line_range(fragment).filter(|_| !rest.is_empty()) {
                    Some((from, to)) => Self::Lines { repo, rev, path, from, to },
                    None => Self::Code { repo, rev, path },
                })
            }
            [owner, repo, "blame", rev, ref rest @ ..] if !rest.is_empty() => {
                Some(Self::Blame { repo: format!("{owner}/{repo}"), rev: decode_name(rev), path: decode_path(rest) })
            }
            [owner, repo, "commits"] => {
                Some(Self::Commits { repo: format!("{owner}/{repo}"), rev: String::new(), path: String::new() })
            }
            [owner, repo, "commits", rev, ref rest @ ..] => {
                Some(Self::Commits { repo: format!("{owner}/{repo}"), rev: decode_name(rev), path: decode_path(rest) })
            }
            [owner, repo, "commit", sha] => Some(Self::Commit { repo: format!("{owner}/{repo}"), sha: (*sha).into() }),
            [owner, repo, "actions"] => Some(Self::Actions {
                repo: format!("{owner}/{repo}"),
                workflow: String::new(),
                query: param("query").unwrap_or_default(),
            }),
            [owner, repo, "actions", "workflows", file] => Some(Self::Actions {
                repo: format!("{owner}/{repo}"),
                workflow: decode_name(file),
                query: param("query").unwrap_or_default(),
            }),
            [owner, repo, "actions", "runs", id, ref rest @ ..] => {
                let (attempt, job) = match rest {
                    ["job", job, ..] => (None, Some(job.parse().ok()?)),
                    ["attempts", n, ..] => (Some(n.parse().ok()?), None),
                    _ => (None, None),
                };
                Some(Self::Run { repo: format!("{owner}/{repo}"), id: id.parse().ok()?, attempt, job })
            }
            [owner, repo, "branches"] => Some(Self::Branches(format!("{owner}/{repo}"))),
            [owner, repo, "tags"] => Some(Self::Tags(format!("{owner}/{repo}"))),
            [owner, repo, "releases", ..] => Some(Self::Releases(format!("{owner}/{repo}"))),
            [owner, repo, "compare"] if expand => {
                Some(Self::NewPull { repo: format!("{owner}/{repo}"), range: String::new() })
            }
            [owner, repo, "compare"] => Some(Self::Compare { repo: format!("{owner}/{repo}"), range: String::new() }),
            [owner, repo, "compare", ref rest @ ..] => {
                let range = decode_path(rest);
                let repo = format!("{owner}/{repo}");
                if expand { Some(Self::NewPull { repo, range }) } else { Some(Self::Compare { repo, range }) }
            }
            [owner, repo, "search"] if kind_param.as_deref() == Some("code") => {
                Some(Self::CodeSearch { repo: Some(format!("{owner}/{repo}")), query: q.unwrap_or_default() })
            }
            _ => None,
        }
    }

    pub fn icon(&self) -> Octicon {
        match self {
            Self::Inbox => Octicon::Inbox,
            Self::Pulls(_) | Self::Pull { .. } | Self::NewPull { .. } => Octicon::GitPullRequest,
            Self::Issues(_) | Self::Issue { .. } | Self::NewIssue(_) => Octicon::IssueOpened,
            Self::Repo(_) => Octicon::Repo,
            Self::Code { .. } | Self::Lines { .. } => Octicon::Code,
            Self::Blame { .. } => Octicon::FileCode,
            Self::Commits { .. } | Self::Commit { .. } => Octicon::GitCommit,
            Self::Branches(_) => Octicon::GitBranch,
            Self::Tags(_) | Self::Releases(_) => Octicon::Tag,
            Self::Compare { .. } => Octicon::GitCompare,
            Self::CodeSearch { .. } => Octicon::Search,
            Self::Actions { .. } | Self::Run { .. } => Octicon::Play,
            Self::Clones => Octicon::DeviceDesktop,
            Self::Local { .. } => Octicon::Repo,
            Self::Settings => Octicon::Gear,
        }
    }

    /// Shown on the tab until the page knows better.
    pub fn title(&self) -> String {
        fn short_repo(repo: &str) -> &str {
            repo.split('/').next_back().unwrap_or(repo)
        }
        match self {
            Self::Inbox => "Inbox".into(),
            Self::Pulls(_) => "Pull requests".into(),
            Self::Issues(_) => "Issues".into(),
            Self::Settings => "Settings".into(),
            Self::Pull { repo, number } | Self::Issue { repo, number } => {
                format!("{} #{number}", short_repo(repo))
            }
            Self::NewIssue(repo) => format!("New issue · {}", short_repo(repo)),
            Self::NewPull { repo, .. } => format!("New pull request · {}", short_repo(repo)),
            Self::Repo(repo) => repo.clone(),
            Self::Code { repo, path, .. } | Self::Lines { repo, path, .. } => {
                if path.is_empty() {
                    repo.clone()
                } else {
                    format!("{} · {}", path.rsplit('/').next().unwrap_or(path), short_repo(repo))
                }
            }
            Self::Blame { repo, path, .. } => {
                format!("Blame {} · {}", path.rsplit('/').next().unwrap_or(path), short_repo(repo))
            }
            Self::Commits { repo, .. } => format!("Commits · {}", short_repo(repo)),
            Self::Commit { repo, sha } => {
                let s = &sha[..sha.len().min(7)];
                format!("{s} · {}", short_repo(repo))
            }
            Self::Branches(repo) => format!("Branches · {}", short_repo(repo)),
            Self::Tags(repo) => format!("Tags · {}", short_repo(repo)),
            Self::Releases(repo) => format!("Releases · {}", short_repo(repo)),
            Self::Compare { repo, .. } => format!("Compare · {}", short_repo(repo)),
            Self::CodeSearch { query, .. } => {
                if query.is_empty() {
                    "Code search".into()
                } else {
                    format!("Search: {query}")
                }
            }
            Self::Actions { repo, .. } => format!("Actions · {}", short_repo(repo)),
            Self::Run { repo, id, .. } => format!("Run {id} · {}", short_repo(repo)),
            Self::Clones => "Local repositories".into(),
            Self::Local { path } => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| path.display().to_string()),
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
            Route::NewIssue(repo()),
            Route::NewPull { repo: repo(), range: String::new() },
            Route::NewPull { repo: repo(), range: "main...feat/x".into() },
            Route::Repo(repo()),
            Route::Code { repo: repo(), rev: "main".into(), path: String::new() },
            Route::Code { repo: repo(), rev: "main".into(), path: "src/lib.rs".into() },
            Route::Code { repo: repo(), rev: "a+b".into(), path: "c++/50% off #1?.txt".into() },
            Route::Lines { repo: repo(), rev: "main".into(), path: "src/a b.rs".into(), from: 3, to: 3 },
            Route::Lines { repo: repo(), rev: "main".into(), path: "src/lib.rs".into(), from: 3, to: 9 },
            Route::Blame { repo: repo(), rev: "main".into(), path: "src/lib.rs".into() },
            Route::Commits { repo: repo(), rev: String::new(), path: String::new() },
            Route::Commits { repo: repo(), rev: "main".into(), path: String::new() },
            Route::Commits { repo: repo(), rev: "main".into(), path: "src/lib.rs".into() },
            Route::Commit { repo: repo(), sha: "abc1234def5678".into() },
            Route::Branches(repo()),
            Route::Tags(repo()),
            Route::Releases(repo()),
            Route::Compare { repo: repo(), range: "main...feat/x".into() },
            Route::Actions { repo: repo(), workflow: String::new(), query: String::new() },
            Route::Actions { repo: repo(), workflow: "ci.yml".into(), query: "branch:feat/x is:failure".into() },
            Route::Run { repo: repo(), id: 7, attempt: None, job: None },
            Route::Run { repo: repo(), id: 7, attempt: Some(2), job: None },
            Route::Run { repo: repo(), id: 7, attempt: None, job: Some(9) },
            Route::CodeSearch { repo: None, query: "fn main".into() },
            Route::CodeSearch { repo: Some(repo()), query: "Vec<u8>".into() },
        ] {
            assert_eq!(Route::from_url(&route.url()), Some(route));
        }
    }

    #[test]
    fn reads_line_ranges() {
        assert_eq!(line_range("L10-L20"), Some((10, 20)));
        assert_eq!(line_range("#L20-10"), Some((10, 20)));
        assert_eq!(line_range("L42"), Some((42, 42)));
        assert_eq!(line_range("L4C2-L6C10"), Some((4, 6)));
        for none in ["", "L", "L0", "readme", "Lists", "L5-x"] {
            assert_eq!(line_range(none), None, "{none}");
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
        assert_eq!(
            Route::from_url("https://github.com/o/r/blob/main/src/a.rs#L10-L20"),
            Some(Route::Lines { repo: "o/r".into(), rev: "main".into(), path: "src/a.rs".into(), from: 10, to: 20 })
        );
        assert_eq!(
            Route::from_url("https://github.com/o/r/blob/main/c++/my%20file.cc?plain=1#readme"),
            Some(Route::Code { repo: "o/r".into(), rev: "main".into(), path: "c++/my file.cc".into() })
        );
        assert_eq!(
            Route::from_url("https://github.com/o/r/tree/feat/bar/src/a.rs"),
            Some(Route::Code { repo: "o/r".into(), rev: "feat".into(), path: "bar/src/a.rs".into() })
        );
        assert_eq!(
            Route::from_url("https://github.com/o/r/actions/runs/7/job/9?pr=5#step:4:12"),
            Some(Route::Run { repo: "o/r".into(), id: 7, attempt: None, job: Some(9) })
        );
        assert_eq!(Route::from_url("https://github.com/o/r"), Some(Route::Repo("o/r".into())));
        for url in [
            "https://example.com/o/r/pull/5",
            "https://github.com.evil.io/o/r/pull/5",
            "github.com/o/r/pull/x",
            "https://github.com/settings/profile",
            "https://github.com/orgs/acme",
            "https://github.com/marketplace/actions",
            "https://github.com/topics/rust",
            "https://github.com/explore/email",
            "https://github.com/sponsors/mona",
            "https://github.com/features/actions",
            "https://github.com/login/oauth",
            "https://github.com/about/team",
            "https://github.com/collections/made-in-india",
            "https://github.com/trending/rust",
            "https://github.com/stars/mona",
            "https://github.com/new/import",
            "https://github.com/organizations/new",
            "https://github.com/users/mona",
            "https://github.com/codespaces/new",
            "https://github.com/apps/dependabot",
            "https://github.com/search/advanced",
            "https://github.com/enterprise/startups",
            "https://github.com/pricing/calculator",
            "https://github.com/customer-stories/acme",
            "https://github.com/security/advisories",
            "https://github.com/site/terms",
            "https://github.com/contact/report",
            "",
            "%",
        ] {
            assert_eq!(Route::from_url(url), None, "{url}");
        }
    }
}
