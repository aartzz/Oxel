//! Qualifier table and pure filter/query helpers for `FindPage`.

use sync::find::Kind;
use ui::time;

use crate::terms;

/// One search qualifier for a kind, shared by completions, help and kind-switch cleanup.
#[derive(Debug, Clone, Copy)]
pub(super) struct Qualifier {
    pub key: &'static str,
    pub summary: &'static str,
    pub example: &'static str,
    pub values: &'static [&'static str],
}

pub(super) const TOP_LANGUAGES: &[&str] =
    &["TypeScript", "Python", "JavaScript", "Java", "C#", "C++", "Go", "Rust", "PHP", "Swift"];

pub(crate) const MORE_LANGUAGES: &[&str] = &[
    "TypeScript",
    "Python",
    "JavaScript",
    "Java",
    "C#",
    "C++",
    "Go",
    "Rust",
    "PHP",
    "Swift",
    "C",
    "Kotlin",
    "Ruby",
    "Shell",
    "HTML",
    "CSS",
    "SCSS",
    "Dart",
    "Scala",
    "Elixir",
    "Haskell",
    "Zig",
    "Lua",
    "R",
    "SQL",
    "Dockerfile",
    "Jupyter Notebook",
    "Objective-C",
    "PowerShell",
    "Perl",
    "Clojure",
    "OCaml",
    "Nix",
    "Markdown",
    "YAML",
    "TOML",
];

pub(super) const LICENSES: &[(&str, &str)] = &[
    ("mit", "MIT"),
    ("apache-2.0", "Apache 2.0"),
    ("gpl-3.0", "GPL 3.0"),
    ("bsd-3-clause", "BSD 3-Clause"),
    ("mpl-2.0", "MPL 2.0"),
];

pub(super) const STAR_RANGES: &[(&str, &str)] =
    &[(">1000", "> 1,000"), ("100..1000", "100 – 1,000"), ("10..99", "10 – 99"), ("<10", "< 10")];

pub(super) const FOLLOWER_RANGES: &[(&str, &str)] = &[(">1000", "> 1,000"), ("100..1000", "100 – 1,000")];

pub(super) const DATE_RANGES: &[(&str, i64)] = &[("Past week", 7), ("Past month", 30), ("Past year", 365)];

const REPO_QUALIFIERS: &[Qualifier] = &[
    Qualifier {
        key: "language",
        summary: "Primary programming language",
        example: "language:rust",
        values: TOP_LANGUAGES,
    },
    Qualifier {
        key: "stars",
        summary: "Number of stars or range",
        example: "stars:>1000",
        values: &[">1000", "100..1000", "10..99", "<10"],
    },
    Qualifier { key: "pushed", summary: "Date of last push", example: "pushed:>2026-01-01", values: &[] },
    Qualifier {
        key: "license",
        summary: "SPDX license key",
        example: "license:mit",
        values: &["mit", "apache-2.0", "gpl-3.0", "bsd-3-clause", "mpl-2.0"],
    },
    Qualifier {
        key: "archived",
        summary: "Whether the repository is archived",
        example: "archived:false",
        values: &["true", "false"],
    },
    Qualifier { key: "fork", summary: "Include or require forks", example: "fork:true", values: &["true", "only"] },
    Qualifier {
        key: "template",
        summary: "Template repositories only",
        example: "template:true",
        values: &["true", "false"],
    },
    Qualifier { key: "is", summary: "Repository visibility", example: "is:public", values: &["public", "private"] },
    Qualifier { key: "topic", summary: "Repositories with a topic", example: "topic:rust", values: &[] },
    Qualifier { key: "user", summary: "Repositories owned by a user", example: "user:acme", values: &[] },
    Qualifier { key: "org", summary: "Repositories in an organization", example: "org:acme", values: &[] },
    Qualifier {
        key: "sort",
        summary: "Order of results",
        example: "sort:stars-desc",
        values: &["stars-desc", "stars-asc", "forks-desc", "forks-asc", "updated-desc", "updated-asc"],
    },
];

const PEOPLE_QUALIFIERS: &[Qualifier] = &[
    Qualifier { key: "type", summary: "People or organizations", example: "type:user", values: &["user", "org"] },
    Qualifier {
        key: "followers",
        summary: "Follower count or range",
        example: "followers:>1000",
        values: &[">1000", "100..1000"],
    },
    Qualifier {
        key: "language",
        summary: "Language of their repositories",
        example: "language:rust",
        values: TOP_LANGUAGES,
    },
    Qualifier { key: "location", summary: "City, region or country", example: "location:Stockholm", values: &[] },
    Qualifier {
        key: "repos",
        summary: "Number of repositories",
        example: "repos:>10",
        values: &[">10", ">50", ">100"],
    },
    Qualifier {
        key: "sort",
        summary: "Order of results",
        example: "sort:followers-desc",
        values: &[
            "followers-desc",
            "followers-asc",
            "repositories-desc",
            "repositories-asc",
            "joined-desc",
            "joined-asc",
        ],
    },
];

const COMMIT_QUALIFIERS: &[Qualifier] = &[
    Qualifier { key: "author", summary: "Commit author login", example: "author:ada", values: &[] },
    Qualifier { key: "repo", summary: "Repository owner/name", example: "repo:acme/rocket", values: &[] },
    Qualifier { key: "committer-date", summary: "Date committed", example: "committer-date:>2026-01-01", values: &[] },
    Qualifier { key: "author-date", summary: "Date authored", example: "author-date:>2026-01-01", values: &[] },
    Qualifier {
        key: "merge",
        summary: "Include or exclude merge commits",
        example: "merge:false",
        values: &["false", "true"],
    },
    Qualifier {
        key: "sort",
        summary: "Order of results",
        example: "sort:committer-date-desc",
        values: &["author-date-desc", "author-date-asc", "committer-date-desc", "committer-date-asc"],
    },
];

const DISCUSSION_QUALIFIERS: &[Qualifier] = &[
    Qualifier {
        key: "is",
        summary: "Answered or open state",
        example: "is:answered",
        values: &["answered", "unanswered", "open", "closed"],
    },
    Qualifier { key: "repo", summary: "Repository owner/name", example: "repo:acme/rocket", values: &[] },
    Qualifier { key: "author", summary: "Discussion author login", example: "author:mona-dev", values: &[] },
    Qualifier { key: "org", summary: "Organization login", example: "org:acme", values: &[] },
];

const TOPIC_QUALIFIERS: &[Qualifier] = &[Qualifier {
    key: "is",
    summary: "Featured or curated topics",
    example: "is:featured",
    values: &["featured", "curated"],
}];

pub(super) fn qualifiers(kind: Kind) -> &'static [Qualifier] {
    match kind {
        Kind::Repositories => REPO_QUALIFIERS,
        Kind::People => PEOPLE_QUALIFIERS,
        Kind::Commits => COMMIT_QUALIFIERS,
        Kind::Discussions => DISCUSSION_QUALIFIERS,
        Kind::Topics => TOPIC_QUALIFIERS,
    }
}

pub(super) fn since_days(now_unix: i64, days: i64) -> String {
    format!(">{}", time::iso_day(now_unix - days * 86_400))
}

pub(super) fn has_value(query: &str, key: &str, value: &str) -> bool {
    terms::values(query, key).iter().any(|v| v.eq_ignore_ascii_case(value))
}

pub(super) fn first_value(query: &str, key: &str) -> Option<String> {
    terms::values(query, key).into_iter().next()
}

/// Sets `key:value`, or removes `key` when that exact value is already active.
pub(super) fn toggle_key(query: &str, key: &str, value: &str) -> String {
    if has_value(query, key, value) {
        terms::set(query, key, &[])
    } else {
        terms::set(query, key, &[terms::term(key, value)])
    }
}

/// Toggles `key:value` while replacing only values in `group` (e.g. `is:open`/`is:closed` without touching `is:answered`).
pub(super) fn toggle_group(query: &str, key: &str, value: &str, group: &[&str]) -> String {
    let active = has_value(query, key, value);
    let matches_group = |term: &str| {
        let Some((k, v)) = term.split_once(':') else { return false };
        let v = v.replace('"', "");
        k.eq_ignore_ascii_case(key) && group.iter().any(|g| g.eq_ignore_ascii_case(&v))
    };
    if active {
        terms::replace(query, matches_group, &[])
    } else {
        terms::replace(query, matches_group, &[terms::term(key, value)])
    }
}

/// Replaces `key:` with `value`, or removes `key:` when `value` is blank.
pub(super) fn set_text(query: &str, key: &str, value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() { terms::set(query, key, &[]) } else { terms::set(query, key, &[terms::term(key, trimmed)]) }
}

fn term_pair(term: &str) -> Option<(&str, String)> {
    let (k, v) = term.split_once(':')?;
    if k.is_empty() || k.starts_with('-') || !k.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-') {
        return None;
    }
    Some((k, v.replace('"', "")))
}

fn is_filter_for(kind: Kind, term: &str) -> bool {
    let Some((k, v)) = term_pair(term) else { return false };
    if k.eq_ignore_ascii_case("sort") {
        return false;
    }
    qualifiers(kind).iter().any(|q| {
        if !q.key.eq_ignore_ascii_case(k) {
            return false;
        }
        // `is:` values are kind-specific (`is:public` vs `is:answered` vs `is:featured`).
        if q.key == "is" { q.values.iter().any(|allowed| allowed.eq_ignore_ascii_case(&v)) } else { true }
    })
}

pub(super) fn has_any_filter(kind: Kind, query: &str) -> bool {
    terms::terms(query).any(|t| is_filter_for(kind, t))
}

/// Removes all sidebar filter qualifiers for `kind`, keeping free words and any `sort:`.
pub(super) fn clear_filters(kind: Kind, query: &str) -> String {
    terms::replace(query, |t| is_filter_for(kind, t), &[])
}

const KINDS: [Kind; 5] = [Kind::Repositories, Kind::People, Kind::Commits, Kind::Discussions, Kind::Topics];

/// Drops qualifiers (and `sort:`) that `next_kind` does not understand when switching kinds.
/// A word that no kind knows stays, because someone typed it: `fix:` or `std::vec`.
pub(super) fn drop_unknown(query: &str, next_kind: Kind) -> String {
    terms::replace(
        query,
        |term| {
            let Some((k, v)) = term_pair(term) else { return false };
            if k.eq_ignore_ascii_case("sort") {
                return true;
            }
            let known = qualifiers(next_kind).iter().find(|q| q.key.eq_ignore_ascii_case(k));
            match known {
                None => KINDS.iter().flat_map(|kind| qualifiers(*kind)).any(|q| q.key.eq_ignore_ascii_case(k)),
                Some(q) if q.key == "is" => !q.values.iter().any(|allowed| allowed.eq_ignore_ascii_case(&v)),
                Some(_) => false,
            }
        },
        &[],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_clear_and_quoted_values_with_spaces() {
        let q = toggle_key("rocket", "language", "Jupyter Notebook");
        assert_eq!(q, "rocket language:\"Jupyter Notebook\"");
        assert!(has_value(&q, "language", "Jupyter Notebook"));
        assert!(has_any_filter(Kind::Repositories, &q));

        // Second toggle removes it.
        assert_eq!(toggle_key(&q, "language", "Jupyter Notebook"), "rocket");

        // Group toggles keep independent `is:` flags intact.
        let d = toggle_group("roadmap", "is", "answered", &["answered", "unanswered"]);
        let d = toggle_group(&d, "is", "open", &["open", "closed"]);
        assert_eq!(d, "roadmap is:answered is:open");
        assert_eq!(toggle_group(&d, "is", "answered", &["answered", "unanswered"]), "roadmap is:open");

        // Clearing filters keeps free words and sort.
        let full = "rocket language:\"Jupyter Notebook\" stars:>1000 archived:false sort:stars-desc";
        assert_eq!(clear_filters(Kind::Repositories, full), "rocket sort:stars-desc");
    }

    #[test]
    fn switching_kinds_drops_unknown_qualifiers_and_sort() {
        let q = "rocket language:rust stars:>1000 is:public sort:stars-desc";
        // People knows `language:`, not `stars:`, `is:public`, or `sort:stars-desc`.
        assert_eq!(drop_unknown(q, Kind::People), "rocket language:rust");
        // Discussions doesn't know `language:` or `stars:` or `is:public`.
        assert_eq!(drop_unknown(q, Kind::Discussions), "rocket");
        // Discussions `is:answered` is dropped for Topics, while `is:featured` is kept.
        assert_eq!(drop_unknown("rust is:answered is:featured", Kind::Topics), "rust is:featured");
        // Commits keeps `author:` and `repo:` and drops `stars:`.
        assert_eq!(
            drop_unknown("fix author:ada repo:acme/rocket stars:>10", Kind::Commits),
            "fix author:ada repo:acme/rocket"
        );
        assert_eq!(drop_unknown("fix: std::vec stars:>10", Kind::Commits), "fix: std::vec");
    }
}
