//! Earlier manual starts of a workflow. GitHub's API doesn't report the inputs a run was started
//! with, so Oxel keeps the last few itself.

use github::actions::{Input, InputKind, InputValues};
use serde::{Deserialize, Serialize};
use store::Store;
use ui::time;

const MOST: usize = 5;
const MAX_BRANCH: usize = 24;
const MAX_INPUTS: usize = 44;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    pub branch: String,
    pub inputs: InputValues,
    pub at: i64,
}

fn key(account: u64, repo: &str, workflow: &str) -> String {
    format!("started:{account}:{repo}:{workflow}")
}

fn sensitive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["secret", "token", "password", "key"].iter().any(|word| lower.contains(word))
}

fn clean(inputs: &InputValues) -> InputValues {
    inputs.iter().filter(|(name, _)| !sensitive(name)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

pub fn list(store: &Store, account: u64, repo: &str, workflow: &str) -> Vec<Earlier> {
    store.setting(&key(account, repo, workflow)).ok().flatten().unwrap_or_default()
}

/// Remembers a manual start: newest first, without duplicates, at most five, never secrets.
pub fn save(store: &Store, account: u64, repo: &str, workflow: &str, branch: String, inputs: &InputValues, at: i64) {
    let inputs = clean(inputs);
    let mut all = list(store, account, repo, workflow);
    all.retain(|e| e.branch != branch || e.inputs != inputs);
    all.insert(0, Earlier { branch, inputs, at });
    all.truncate(MOST);
    let _ = store.set_setting(&key(account, repo, workflow), &all);
}

/// Values for the workflow's current inputs, taking what still fits from an earlier start.
pub fn merge(asked: &[Input], saved: &InputValues) -> Vec<String> {
    asked.iter().map(|input| value_for(input, saved.get(&input.name).map(String::as_str))).collect()
}

fn value_for(input: &Input, saved: Option<&str>) -> String {
    let Some(saved) = saved else { return input.default.clone() };
    match &input.kind {
        InputKind::Switch => match saved {
            "true" | "false" => saved.into(),
            _ => input.default.clone(),
        },
        InputKind::Choice(options) => {
            if options.iter().any(|o| o == saved) {
                saved.into()
            } else {
                input.default.clone()
            }
        }
        InputKind::Number => {
            if saved.parse::<f64>().is_ok() {
                saved.into()
            } else {
                input.default.clone()
            }
        }
        InputKind::Text | InputKind::Environment => saved.into(),
    }
}

fn cut(text: &str, most: usize) -> String {
    let mut chars = text.chars();
    let kept: String = chars.by_ref().take(most).collect();
    if chars.next().is_some() {
        let mut short: String = kept.chars().take(most.saturating_sub(1)).collect();
        short.push('…');
        short
    } else {
        kept
    }
}

/// One menu line: "main · dry=true, level=debug · 2 hours ago".
pub fn line(entry: &Earlier, now: i64) -> String {
    let branch = cut(&entry.branch, MAX_BRANCH);
    let when = time::ago_unix(entry.at, now);
    if entry.inputs.is_empty() {
        return format!("{branch} · {when}");
    }
    let pairs = entry
        .inputs
        .iter()
        .map(|(k, v)| format!("{k}={}", v.replace(['\r', '\n'], " ")))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{branch} · {} · {when}", cut(&pairs, MAX_INPUTS))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn map(pairs: &[(&str, &str)]) -> InputValues {
        pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    fn input(name: &str, kind: InputKind, default: &str) -> Input {
        Input { name: name.into(), description: String::new(), required: false, default: default.into(), kind }
    }

    #[test]
    fn remembers_five_newest_different_starts_without_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        let secret = map(&[
            ("level", "debug"),
            ("api_secret", "s1"),
            ("AUTH_TOKEN", "t1"),
            ("db_password", "p1"),
            ("signingKey", "k1"),
        ]);
        save(&store, 1, "o/r", "ci.yml", "main".into(), &secret, 100);
        let saved = list(&store, 1, "o/r", "ci.yml");
        assert_eq!(saved, [Earlier { branch: "main".into(), inputs: map(&[("level", "debug")]), at: 100 }]);

        // Same branch and inputs moves to the front with the new time.
        save(&store, 1, "o/r", "ci.yml", "dev".into(), &map(&[("level", "info")]), 200);
        save(&store, 1, "o/r", "ci.yml", "main".into(), &map(&[("level", "debug")]), 300);
        let saved = list(&store, 1, "o/r", "ci.yml");
        assert_eq!(saved.len(), 2);
        assert_eq!((saved[0].branch.as_str(), saved[0].at), ("main", 300));

        // More than five drops the oldest.
        for n in 0..6 {
            save(&store, 1, "o/r", "ci.yml", format!("b{n}"), &InputValues::new(), 400 + n);
        }
        let saved = list(&store, 1, "o/r", "ci.yml");
        assert_eq!(saved.len(), MOST);
        assert_eq!(saved[0].branch, "b5");
        assert_eq!(saved[4].branch, "b1");
        assert!(list(&store, 1, "o/r", "other.yml").is_empty());
    }

    #[test]
    fn merges_into_current_workflow_inputs() {
        let asked = vec![
            input("level", InputKind::Choice(vec!["info".into(), "debug".into()]), "info"),
            input("target", InputKind::Choice(vec!["staging".into(), "prod".into()]), "staging"),
            input("dry", InputKind::Switch, "false"),
            input("retries", InputKind::Number, "3"),
            input("note", InputKind::Text, "hello"),
        ];
        let saved = map(&[
            ("level", "debug"),
            ("target", "canary"),
            ("dry", "true"),
            ("retries", "not-a-number"),
            ("removed", "old"),
        ]);
        assert_eq!(merge(&asked, &saved), vec!["debug", "staging", "true", "3", "hello"]);
    }

    #[test]
    fn formats_and_cuts_menu_lines() {
        let now = 10_000;
        let entry =
            Earlier { branch: "main".into(), inputs: map(&[("level", "debug"), ("dry", "true")]), at: now - 7200 };
        assert_eq!(line(&entry, now), "main · dry=true, level=debug · 2 hours ago");

        let plain = Earlier { branch: "main".into(), inputs: InputValues::new(), at: now - 60 };
        assert_eq!(line(&plain, now), "main · 1 minute ago");

        let long = Earlier {
            branch: "feature/very-long-branch-name-for-release".into(),
            inputs: map(&[("message", "a very long value that should be cut off before it fills the menu")]),
            at: now - 3600,
        };
        let text = line(&long, now);
        assert!(text.starts_with("feature/very-long-branc… · message="), "{text}");
        assert!(text.ends_with("… · 1 hour ago"), "{text}");
    }
}
