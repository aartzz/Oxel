//! What GitHub says when it stops a push because of a secret.

/// A secret that GitHub found in the commits of a push.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlockedSecret {
    /// "GitHub Personal Access Token".
    pub kind: String,
    /// Commit and path, with the line: `("8728dbe6", "config.py:4")`.
    pub places: Vec<(String, String)>,
    /// The repository and the id with which it can be let through. Not for everyone.
    pub unblock: Option<(String, String)>,
}

/// The secrets in git's output. Empty if the push failed for another reason.
pub fn blocked_secrets(output: &str) -> Vec<BlockedSecret> {
    if !output.to_ascii_lowercase().contains("push protection") {
        return vec![];
    }
    let mut all: Vec<BlockedSecret> = vec![];
    for line in output.lines() {
        let line = line.trim().trim_start_matches("remote:").trim();
        let bare = line.trim_matches(['\u{2014}', '-', ' ']);
        // The name stands between two rules: "—— GitHub Personal Access Token ————".
        if line.starts_with("\u{2014}\u{2014}") && !bare.is_empty() {
            all.push(BlockedSecret { kind: bare.into(), ..Default::default() });
            continue;
        }
        let Some(secret) = all.last_mut() else { continue };
        if let Some(commit) = line.strip_prefix("- commit:") {
            secret.places.push((commit.trim().into(), String::new()));
        } else if let Some(path) = line.strip_prefix("path:") {
            if let Some(place) = secret.places.last_mut() {
                place.1 = path.trim().into();
            }
        } else if let Some((before, id)) = line.split_once("/security/secret-scanning/unblock-secret/")
            && let [name, owner, ..] = before.rsplit('/').collect::<Vec<_>>()[..]
        {
            secret.unblock = Some((format!("{owner}/{name}"), id.trim().into()));
        }
    }
    all
}

/// A push that the rules of a branch stopped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RefusedPush {
    pub branch: String,
    /// GitHub's reasons, one sentence each.
    pub reasons: Vec<String>,
}

/// Which branch refused a push and why. None if the push failed for another reason.
pub fn refused_push(output: &str) -> Option<RefusedPush> {
    let mut branch: Option<String> = None;
    let mut reasons: Vec<String> = vec![];
    let mut push_protection = false;
    let mut add = |text: &str| {
        let text = text.trim();
        if !text.is_empty() && !reasons.iter().any(|r| r == text) {
            reasons.push(text.into());
        }
    };
    for line in output.lines() {
        let Some(rest) = line.trim_end().strip_prefix("remote:") else { continue };
        if let Some(reason) = rest.strip_prefix(" - ") {
            if reason.trim().eq_ignore_ascii_case("GITHUB PUSH PROTECTION") {
                push_protection = true;
            } else {
                add(reason);
            }
            continue;
        }
        let trimmed = rest.trim_start();
        if let Some(err) = trimmed.strip_prefix("error: ") {
            if err.starts_with("GH013:") || err.starts_with("GH006:") {
                if branch.is_none()
                    && let Some((_, after)) = err.split_once("refs/heads/")
                {
                    let name = after.strip_suffix('.').unwrap_or(after);
                    if !name.is_empty() {
                        branch = Some(name.into());
                    }
                }
            } else if branch.is_some() {
                add(err);
            }
        }
    }
    let branch = branch?;
    if reasons.is_empty() && push_protection {
        return None;
    }
    Some(RefusedPush { branch, reasons })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFUSED: &str = "\
remote: error: GH013: Repository rule violations found for refs/heads/main.
remote:
remote: - GITHUB PUSH PROTECTION
remote:   \u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}
remote:     Resolve the following violations before pushing again
remote:
remote:     - Push cannot contain secrets
remote:
remote:       \u{2014}\u{2014} Demo Access Token \u{2014}\u{2014}\u{2014}\u{2014}
remote:        locations:
remote:          - commit: 8728dbe67
remote:            path: config.py:4
remote:          - commit: 11aa22bb3
remote:            path: old/config.py:9
remote:
remote:        (?) To push, remove secret from commit(s) or follow this URL to allow the secret.
remote:        https://github.com/acme/rocket/security/secret-scanning/unblock-secret/2abcDEF
remote:
remote:       \u{2014}\u{2014} Demo Signing Key \u{2014}\u{2014}\u{2014}\u{2014}
remote:        locations:
remote:          - commit: 8728dbe67
remote:            path: key.pem:1
To github.com:acme/rocket.git
 ! [remote rejected] main -> main (push declined due to repository rule violations)
";

    #[test]
    fn finds_each_secret_with_its_places() {
        let all = blocked_secrets(REFUSED);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].kind, "Demo Access Token");
        assert_eq!(all[0].places[1], ("11aa22bb3".into(), "old/config.py:9".into()));
        assert_eq!(all[0].unblock, Some(("acme/rocket".into(), "2abcDEF".into())));
        assert_eq!((all[1].kind.as_str(), all[1].unblock.as_ref()), ("Demo Signing Key", None));
    }

    #[test]
    fn other_refusals_have_none() {
        assert!(blocked_secrets("remote: error: GH006: Protected branch update failed").is_empty());
    }

    #[test]
    fn refused_push_parses_gh013_and_deduplicates() {
        let out = "\
remote: error: GH013: Repository rule violations found for refs/heads/main.   \n\
remote: Review all repository rules at https://github.com/acme/rocket/rules   \n\
remote: - Changes must be made through a pull request.   \n\
remote: - Required status check \"ci/test\" is expected.\n\
remote: - Changes must be made through a pull request.\n\
remote: - Cannot force-push to this branch   \n\
remote:   - commit: 8728dbe67\n\
To github.com:acme/rocket.git\n\
 ! [remote rejected] main -> main (push declined due to repository rule violations)\n";
        assert_eq!(
            refused_push(out),
            Some(RefusedPush {
                branch: "main".into(),
                reasons: vec![
                    "Changes must be made through a pull request.".into(),
                    "Required status check \"ci/test\" is expected.".into(),
                    "Cannot force-push to this branch".into(),
                ],
            })
        );
    }

    #[test]
    fn refused_push_parses_gh006_both_kinds() {
        let err_style = "\
remote: error: GH006: Protected branch update failed for refs/heads/feature/x.  \n\
remote: error: Changes must be made through a pull request.  \n";
        assert_eq!(
            refused_push(err_style),
            Some(RefusedPush {
                branch: "feature/x".into(),
                reasons: vec!["Changes must be made through a pull request.".into()],
            })
        );

        let dash_style = "\
remote: error: GH006: Protected branch update failed for refs/heads/release/v1.2.3.\n\
remote: - Cannot force-push to this branch\n";
        assert_eq!(
            refused_push(dash_style),
            Some(RefusedPush {
                branch: "release/v1.2.3".into(),
                reasons: vec!["Cannot force-push to this branch".into()],
            })
        );
    }

    #[test]
    fn refused_push_handles_secrets_and_non_rule_failures() {
        assert_eq!(refused_push(REFUSED), None);
        assert_eq!(refused_push(" ! [rejected]        main -> main (fetch first)\n"), None);
        assert_eq!(refused_push("remote: error: GH013: Repository rule violations found for refs/tags/v1.0.\n"), None);

        let mixed = format!("{REFUSED}\nremote: - Changes must be made through a pull request.\n");
        assert_eq!(
            refused_push(&mixed),
            Some(RefusedPush {
                branch: "main".into(),
                reasons: vec!["Changes must be made through a pull request.".into()],
            })
        );

        let bare = "remote: error: GH013: Repository rule violations found for refs/heads/main.\n";
        assert_eq!(refused_push(bare), Some(RefusedPush { branch: "main".into(), reasons: vec![] }));
    }
}
