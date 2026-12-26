//! The permissions of a sign-in: which ones cover others, and what they allow.

/// Asked for each time they are needed and never kept: too much can go wrong with them.
pub const ONCE: &[&str] = &["delete_repo"];

/// What a permission includes besides itself. GitHub leaves out of its answer what another one
/// covers already.
const COVERED: &[(&str, &[&str])] = &[
    ("repo", &["repo:status", "repo_deployment", "public_repo", "repo:invite", "security_events"]),
    ("user", &["read:user", "user:email", "user:follow"]),
    ("project", &["read:project"]),
    ("admin:org", &["write:org", "read:org", "manage_runners:org"]),
    ("write:org", &["read:org"]),
    ("write:packages", &["read:packages"]),
    ("admin:public_key", &["write:public_key", "read:public_key"]),
    ("write:public_key", &["read:public_key"]),
    ("admin:gpg_key", &["write:gpg_key", "read:gpg_key"]),
    ("write:gpg_key", &["read:gpg_key"]),
    ("admin:ssh_signing_key", &["write:ssh_signing_key", "read:ssh_signing_key"]),
    ("write:ssh_signing_key", &["read:ssh_signing_key"]),
    ("admin:repo_hook", &["write:repo_hook", "read:repo_hook"]),
    ("codespace", &["codespace:secrets"]),
];

/// Whether `granted`, as GitHub lists it, allows `scope`.
pub fn covers(granted: &str, scope: &str) -> bool {
    let includes = |has: &str| COVERED.iter().any(|(all, some)| *all == has && some.contains(&scope));
    granted.split([',', ' ']).any(|has| has == scope || includes(has))
}

/// What a permission lets Oxel do, to go after "Oxel can".
pub fn meaning(scope: &str) -> &str {
    match scope {
        "user" => "edit your profile, status and emails, see usage, and block people",
        "workflow" => "change the files of workflows",
        "read:packages" => "show packages",
        "write:packages" => "restore packages",
        "delete:packages" => "delete packages",
        "codespace" => "start, stop and delete your codespaces",
        "write:org" => "change who is in your organizations and teams",
        "admin:org" => "change your organizations and their teams",
        "admin:org_hook" => "change the webhooks of your organizations",
        "admin:public_key" => "add and remove your SSH keys",
        "admin:gpg_key" => "add and remove your GPG keys",
        "admin:ssh_signing_key" => "add and remove your signing keys",
        "delete_repo" => "delete repositories",
        other => other,
    }
}

/// All of them in one sentence: "delete repositories, and show packages".
pub fn meanings<S: AsRef<str>>(scopes: &[S]) -> String {
    let all: Vec<_> = scopes.iter().map(|s| meaning(s.as_ref())).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{}, and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_larger_permission_covers_smaller_ones() {
        assert!(covers("repo,user", "user:follow"));
        assert!(covers("repo user", "repo"));
        assert!(covers("admin:org", "read:org"));
        assert!(!covers("read:user,repo", "user"));
        assert!(!covers("", "repo"));
    }

    #[test]
    fn says_what_they_allow() {
        assert_eq!(meanings(&["delete_repo"]), "delete repositories");
        assert_eq!(
            meanings(&["read:packages", "delete:packages", "delete_repo"]),
            "show packages, delete packages, and delete repositories"
        );
        assert_eq!(meanings::<&str>(&[]), "");
    }
}
