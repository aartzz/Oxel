//! Check-run annotations, dependency diffs and CODEOWNERS errors from GitHub's REST API.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::models::null_default;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Annotation {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub start_line: u64,
    #[serde(deserialize_with = "null_default")]
    pub end_line: u64,
    pub start_column: Option<u64>,
    pub end_column: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub annotation_level: String,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub message: String,
    #[serde(deserialize_with = "null_default")]
    pub raw_details: String,
}

impl Annotation {
    pub fn is_failure(&self) -> bool {
        self.annotation_level.eq_ignore_ascii_case("failure")
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hole {
    #[serde(deserialize_with = "null_default")]
    pub severity: String,
    #[serde(deserialize_with = "null_default")]
    pub advisory_ghsa_id: String,
    #[serde(deserialize_with = "null_default")]
    pub advisory_summary: String,
    #[serde(deserialize_with = "null_default")]
    pub advisory_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DependencyChange {
    #[serde(deserialize_with = "null_default")]
    pub change_type: String,
    #[serde(deserialize_with = "null_default")]
    pub manifest: String,
    #[serde(deserialize_with = "null_default")]
    pub ecosystem: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub version: String,
    #[serde(deserialize_with = "null_default")]
    pub package_url: String,
    pub license: Option<String>,
    pub source_repository_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub scope: String,
    #[serde(deserialize_with = "null_default")]
    pub vulnerabilities: Vec<Hole>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dependency {
    pub manifest: String,
    pub ecosystem: String,
    pub name: String,
    pub old: Option<String>,
    pub new: Option<String>,
    pub license: Option<String>,
    pub holes: Vec<Hole>,
}

/// Pairs removed and added versions of the same package in each manifest.
///
/// Holes and license come from the added side when present, or from the removed side otherwise.
/// Returned sorted with vulnerable dependencies first, then by manifest and package name.
pub fn dependencies(changes: Vec<DependencyChange>) -> Vec<Dependency> {
    let mut by_key: BTreeMap<(String, String, String), Dependency> = BTreeMap::new();

    for change in changes {
        let added = match change.change_type.as_str() {
            "added" => true,
            "removed" => false,
            _ => continue,
        };
        let key = (change.manifest.clone(), change.ecosystem.clone(), change.name.clone());
        let entry = by_key.entry(key).or_insert_with(|| Dependency {
            manifest: change.manifest,
            ecosystem: change.ecosystem,
            name: change.name,
            old: None,
            new: None,
            license: None,
            holes: Vec::new(),
        });
        if added {
            entry.new = Some(change.version);
            entry.license = change.license;
            entry.holes = change.vulnerabilities;
        } else {
            entry.old = Some(change.version);
            if entry.new.is_none() {
                entry.license = change.license;
                entry.holes = change.vulnerabilities;
            }
        }
    }

    let mut out: Vec<Dependency> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        a.holes
            .is_empty()
            .cmp(&b.holes.is_empty())
            .then_with(|| a.manifest.cmp(&b.manifest))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.ecosystem.cmp(&b.ecosystem))
    });
    out
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeownersError {
    #[serde(deserialize_with = "null_default")]
    pub line: u64,
    #[serde(deserialize_with = "null_default")]
    pub column: u64,
    #[serde(deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub source: String,
    pub suggestion: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub message: String,
    #[serde(deserialize_with = "null_default")]
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeownersErrors {
    #[serde(deserialize_with = "null_default")]
    pub errors: Vec<CodeownersError>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_annotation() {
        let json = r#"[
            {
                "path": "src/lib.rs",
                "start_line": 12,
                "end_line": 14,
                "start_column": 5,
                "end_column": 10,
                "annotation_level": "failure",
                "title": "type mismatch",
                "message": "expected `u64`, found `String`",
                "raw_details": "error[E0308]"
            },
            {
                "path": "src/main.rs",
                "start_line": 3,
                "end_line": 3,
                "start_column": null,
                "end_column": null,
                "annotation_level": "warning",
                "title": null,
                "message": "unused variable",
                "raw_details": null
            }
        ]"#;
        let items: Vec<Annotation> = serde_json::from_str(json).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].path, "src/lib.rs");
        assert_eq!(items[0].start_line, 12);
        assert_eq!(items[0].end_line, 14);
        assert_eq!(items[0].start_column, Some(5));
        assert_eq!(items[0].end_column, Some(10));
        assert!(items[0].is_failure());
        assert_eq!(items[0].title, "type mismatch");
        assert_eq!(items[0].raw_details, "error[E0308]");

        assert_eq!(items[1].start_column, None);
        assert_eq!(items[1].end_column, None);
        assert!(!items[1].is_failure());
        assert_eq!(items[1].title, "");
        assert_eq!(items[1].raw_details, "");
    }

    #[test]
    fn parse_dependency_change() {
        let json = r#"{
            "change_type": "added",
            "manifest": "Cargo.lock",
            "ecosystem": "cargo",
            "name": "openssl",
            "version": "0.10.60",
            "package_url": "pkg:cargo/openssl@0.10.60",
            "license": "Apache-2.0",
            "source_repository_url": "https://github.com/sfackler/rust-openssl",
            "scope": "runtime",
            "vulnerabilities": [
                {
                    "severity": "high",
                    "advisory_ghsa_id": "GHSA-xxxx-yyyy-zzzz",
                    "advisory_summary": "Memory leak in X509 verification",
                    "advisory_url": "https://github.com/advisories/GHSA-xxxx-yyyy-zzzz"
                }
            ]
        }"#;
        let change: DependencyChange = serde_json::from_str(json).unwrap();
        assert_eq!(change.change_type, "added");
        assert_eq!(change.manifest, "Cargo.lock");
        assert_eq!(change.ecosystem, "cargo");
        assert_eq!(change.name, "openssl");
        assert_eq!(change.version, "0.10.60");
        assert_eq!(change.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(
            change.source_repository_url.as_deref(),
            Some("https://github.com/sfackler/rust-openssl")
        );
        assert_eq!(change.scope, "runtime");
        assert_eq!(change.vulnerabilities.len(), 1);
        assert_eq!(change.vulnerabilities[0].severity, "high");
        assert_eq!(change.vulnerabilities[0].advisory_ghsa_id, "GHSA-xxxx-yyyy-zzzz");
    }

    #[test]
    fn parse_codeowners_errors() {
        let json = r#"{
            "errors": [
                {
                    "line": 7,
                    "column": 3,
                    "kind": "Invalid owner",
                    "source": "* @ghost",
                    "suggestion": "Check the username",
                    "message": "Invalid owner on line 7",
                    "path": ".github/CODEOWNERS"
                },
                {
                    "line": 12,
                    "column": 1,
                    "kind": "Unknown owner",
                    "source": "/docs/ @org/missing",
                    "suggestion": null,
                    "message": "Unknown owner on line 12",
                    "path": ".github/CODEOWNERS"
                }
            ]
        }"#;
        let parsed: CodeownersErrors = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.errors.len(), 2);
        assert_eq!(parsed.errors[0].line, 7);
        assert_eq!(parsed.errors[0].column, 3);
        assert_eq!(parsed.errors[0].kind, "Invalid owner");
        assert_eq!(parsed.errors[0].suggestion.as_deref(), Some("Check the username"));
        assert_eq!(parsed.errors[0].path, ".github/CODEOWNERS");
        assert_eq!(parsed.errors[1].suggestion, None);
    }

    fn hole(id: &str) -> Hole {
        Hole {
            severity: "high".into(),
            advisory_ghsa_id: id.into(),
            advisory_summary: "summary".into(),
            advisory_url: format!("https://github.com/advisories/{id}"),
        }
    }

    fn change(
        change_type: &str,
        manifest: &str,
        name: &str,
        version: &str,
        license: Option<&str>,
        vulnerabilities: Vec<Hole>,
    ) -> DependencyChange {
        DependencyChange {
            change_type: change_type.into(),
            manifest: manifest.into(),
            ecosystem: "cargo".into(),
            name: name.into(),
            version: version.into(),
            package_url: String::new(),
            license: license.map(Into::into),
            source_repository_url: None,
            scope: "runtime".into(),
            vulnerabilities,
        }
    }

    #[test]
    fn dependencies_pairs_and_sorts() {
        let changes = vec![
            // Raised package: old had a hole and MIT, new has no holes and Apache-2.0.
            change("removed", "Cargo.lock", "serde", "1.0.0", Some("MIT"), vec![hole("GHSA-old")]),
            change("added", "Cargo.lock", "serde", "1.0.2", Some("Apache-2.0"), vec![]),
            // New package with a hole (should sort first).
            change("added", "web/Cargo.lock", "hyper", "1.4.0", Some("MIT"), vec![hole("GHSA-new")]),
            // Removed-only package keeps its license and hole (also sorts before hole-free entries).
            change("removed", "Cargo.lock", "legacy", "0.1.0", Some("ISC"), vec![hole("GHSA-rem")]),
            // Same package name in two different manifests.
            change("added", "Cargo.lock", "shared", "2.0.0", Some("MIT"), vec![]),
            change("added", "tools/Cargo.lock", "shared", "2.1.0", Some("MIT"), vec![]),
        ];

        let deps = dependencies(changes);
        assert_eq!(deps.len(), 5);

        // With holes first, then by manifest and name.
        assert_eq!((deps[0].manifest.as_str(), deps[0].name.as_str()), ("Cargo.lock", "legacy"));
        assert_eq!(deps[0].old.as_deref(), Some("0.1.0"));
        assert_eq!(deps[0].new, None);
        assert_eq!(deps[0].license.as_deref(), Some("ISC"));
        assert_eq!(deps[0].holes.len(), 1);

        assert_eq!((deps[1].manifest.as_str(), deps[1].name.as_str()), ("web/Cargo.lock", "hyper"));
        assert_eq!(deps[1].old, None);
        assert_eq!(deps[1].new.as_deref(), Some("1.4.0"));
        assert_eq!(deps[1].holes.len(), 1);

        // Hole-free entries sorted by manifest, then name.
        assert_eq!((deps[2].manifest.as_str(), deps[2].name.as_str()), ("Cargo.lock", "serde"));
        assert_eq!(deps[2].old.as_deref(), Some("1.0.0"));
        assert_eq!(deps[2].new.as_deref(), Some("1.0.2"));
        assert_eq!(deps[2].license.as_deref(), Some("Apache-2.0"));
        assert!(deps[2].holes.is_empty());

        assert_eq!((deps[3].manifest.as_str(), deps[3].name.as_str()), ("Cargo.lock", "shared"));
        assert_eq!(deps[3].new.as_deref(), Some("2.0.0"));

        assert_eq!(
            (deps[4].manifest.as_str(), deps[4].name.as_str()),
            ("tools/Cargo.lock", "shared")
        );
        assert_eq!(deps[4].new.as_deref(), Some("2.1.0"));
    }
}
