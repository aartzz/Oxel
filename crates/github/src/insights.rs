//! Repository insights: contributor stats, traffic, community profile and SBOM.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::models::{User, null_default};

/// Commit and line totals for one contributor, weekly from `/stats/contributors`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ContributorStats {
    pub author: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub total: u64,
    #[serde(deserialize_with = "null_default")]
    pub weeks: Vec<Week>,
}

/// One Sunday-to-Saturday slice of a contributor's work.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Week {
    /// Start of the week as Unix seconds (Sunday 00:00 UTC).
    #[serde(rename = "w", deserialize_with = "null_default")]
    pub start: i64,
    #[serde(rename = "a", deserialize_with = "null_default")]
    pub added: u64,
    #[serde(rename = "d", deserialize_with = "null_default")]
    pub removed: u64,
    #[serde(rename = "c", deserialize_with = "null_default")]
    pub commits: u64,
}

/// Commit counts for one week from `/stats/commit_activity`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CommitWeek {
    /// Seven daily counts, Sunday first.
    #[serde(deserialize_with = "null_default")]
    pub days: Vec<u64>,
    #[serde(deserialize_with = "null_default")]
    pub total: u64,
    #[serde(deserialize_with = "null_default")]
    pub week: i64,
}

/// `(day, hour, commits)` triples from `/stats/punch_card`, Sunday = 0.
pub type PunchCard = Vec<(u64, u64, u64)>;

/// `(week, additions, deletions)` triples from `/stats/code_frequency`, deletions negative.
pub type CodeFrequency = Vec<(i64, i64, i64)>;

/// Traffic summary from `/traffic/views` or `/traffic/clones`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Traffic {
    #[serde(deserialize_with = "null_default")]
    pub count: u64,
    #[serde(deserialize_with = "null_default")]
    pub uniques: u64,
    #[serde(alias = "views", alias = "clones", deserialize_with = "null_default")]
    pub days: Vec<TrafficDay>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrafficDay {
    #[serde(deserialize_with = "null_default")]
    pub timestamp: String,
    #[serde(deserialize_with = "null_default")]
    pub count: u64,
    #[serde(deserialize_with = "null_default")]
    pub uniques: u64,
}

/// One entry from `/traffic/popular/paths`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PopularPath {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub count: u64,
    #[serde(deserialize_with = "null_default")]
    pub uniques: u64,
}

/// One entry from `/traffic/popular/referrers`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Referrer {
    #[serde(deserialize_with = "null_default")]
    pub referrer: String,
    #[serde(deserialize_with = "null_default")]
    pub count: u64,
    #[serde(deserialize_with = "null_default")]
    pub uniques: u64,
}

/// Health score and standard community files from `/community/profile`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Community {
    #[serde(deserialize_with = "null_default")]
    pub health_percentage: u64,
    pub description: Option<String>,
    pub documentation: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub files: CommunityFiles,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CommunityFiles {
    pub code_of_conduct: Option<CommunityFile>,
    pub code_of_conduct_file: Option<CommunityFile>,
    pub contributing: Option<CommunityFile>,
    pub issue_template: Option<CommunityFile>,
    pub pull_request_template: Option<CommunityFile>,
    pub license: Option<CommunityFile>,
    pub readme: Option<CommunityFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CommunityFile {
    pub html_url: Option<String>,
    pub name: Option<String>,
    pub key: Option<String>,
}

/// Parsed SPDX software bill of materials.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sbom {
    pub packages: Vec<SbomPackage>,
    pub relationships: Vec<SbomRelationship>,
    pub document_describes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SbomPackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub purl: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SbomRelationship {
    #[serde(deserialize_with = "null_default")]
    pub spdx_element_id: String,
    #[serde(deserialize_with = "null_default")]
    pub relationship_type: String,
    #[serde(deserialize_with = "null_default")]
    pub related_spdx_element: String,
}

/// A dependency derived from an [`Sbom`], excluding the repository itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dependency {
    pub package: SbomPackage,
    pub direct: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawSbom {
    #[serde(deserialize_with = "null_default")]
    packages: Vec<RawSbomPackage>,
    #[serde(deserialize_with = "null_default")]
    relationships: Vec<SbomRelationship>,
    #[serde(deserialize_with = "null_default")]
    document_describes: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawSbomPackage {
    #[serde(rename = "SPDXID", deserialize_with = "null_default")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    version_info: String,
    #[serde(deserialize_with = "null_default")]
    license_concluded: String,
    #[serde(deserialize_with = "null_default")]
    license_declared: String,
    #[serde(deserialize_with = "null_default")]
    external_refs: Vec<RawExternalRef>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawExternalRef {
    #[serde(deserialize_with = "null_default")]
    reference_type: String,
    #[serde(deserialize_with = "null_default")]
    reference_locator: String,
}

fn pick_license(concluded: String, declared: String) -> String {
    let usable = |s: &str| !s.is_empty() && !s.eq_ignore_ascii_case("NOASSERTION");
    if usable(&concluded) {
        concluded
    } else if usable(&declared) {
        declared
    } else {
        String::new()
    }
}

impl Sbom {
    /// Parses either a bare SPDX JSON document or GitHub's `{"sbom": {...}}` wrapper.
    pub fn parse(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let inner = match value.get("sbom") {
            Some(sbom) if sbom.is_object() => sbom,
            Some(_) => return None,
            None if value.is_object() => &value,
            None => return None,
        };
        let raw: RawSbom = serde_json::from_value(inner.clone()).ok()?;
        let packages = raw
            .packages
            .into_iter()
            .map(|p| {
                let purl = p
                    .external_refs
                    .into_iter()
                    .find(|r| r.reference_type == "purl")
                    .map(|r| r.reference_locator)
                    .unwrap_or_default();
                SbomPackage {
                    id: p.id,
                    name: p.name,
                    version: p.version_info,
                    license: pick_license(p.license_concluded, p.license_declared),
                    purl,
                }
            })
            .collect();
        Some(Self { packages, relationships: raw.relationships, document_describes: raw.document_describes })
    }

    /// All packages except the repository itself, direct dependencies first and then by name.
    pub fn dependencies(&self) -> Vec<Dependency> {
        let mut roots: HashSet<&str> = self.document_describes.iter().map(String::as_str).collect();
        for rel in &self.relationships {
            if rel.relationship_type == "DESCRIBES" {
                roots.insert(&rel.related_spdx_element);
            }
        }
        let direct_ids: HashSet<&str> = self
            .relationships
            .iter()
            .filter(|r| r.relationship_type == "DEPENDS_ON" && roots.contains(r.spdx_element_id.as_str()))
            .map(|r| r.related_spdx_element.as_str())
            .collect();

        let mut deps: Vec<Dependency> = self
            .packages
            .iter()
            .filter(|p| !roots.contains(p.id.as_str()))
            .map(|p| Dependency { direct: direct_ids.contains(p.id.as_str()), package: p.clone() })
            .collect();
        deps.sort_by(|a, b| b.direct.cmp(&a.direct).then_with(|| a.package.name.cmp(&b.package.name)));
        deps
    }
}

impl SbomPackage {
    /// Package ecosystem name from the purl, normalizing `githubactions` to `"actions"`.
    pub fn ecosystem(&self) -> &str {
        let Some(rest) = self.purl.strip_prefix("pkg:") else {
            return "";
        };
        match rest.split('/').next().unwrap_or("") {
            "githubactions" => "actions",
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contributor_and_commit_stats() {
        let contribs: Vec<ContributorStats> = serde_json::from_str(
            r#"[{
                "author": {"id": 1, "login": "mona-dev", "type": "User"},
                "total": 42,
                "weeks": [{"w": 1734825600, "a": 120, "d": 30, "c": 5}]
            }, {
                "author": null,
                "total": null,
                "weeks": null
            }]"#,
        )
        .unwrap();
        assert_eq!(contribs.len(), 2);
        assert_eq!(contribs[0].author.as_ref().unwrap().login, "mona-dev");
        assert_eq!(contribs[0].total, 42);
        assert_eq!(contribs[0].weeks[0], Week { start: 1734825600, added: 120, removed: 30, commits: 5 });
        assert_eq!(contribs[1].author, None);
        assert_eq!(contribs[1].total, 0);

        let weeks: Vec<CommitWeek> =
            serde_json::from_str(r#"[{"days": [0, 3, 5, 2, 4, 1, 0], "total": 15, "week": 1734825600}]"#).unwrap();
        assert_eq!(weeks[0].days, vec![0, 3, 5, 2, 4, 1, 0]);
        assert_eq!(weeks[0].total, 15);
        assert_eq!(weeks[0].week, 1734825600);

        let punch: PunchCard = serde_json::from_str("[[0, 0, 0], [1, 14, 7]]").unwrap();
        assert_eq!(punch, vec![(0, 0, 0), (1, 14, 7)]);

        let freq: CodeFrequency = serde_json::from_str("[[1734825600, 400, -125]]").unwrap();
        assert_eq!(freq, vec![(1734825600, 400, -125)]);
    }

    #[test]
    fn traffic_views_clones_and_lists() {
        let views: Traffic = serde_json::from_str(
            r#"{"count": 120, "uniques": 40, "views": [{"timestamp": "2026-12-20T00:00:00Z", "count": 12, "uniques": 6}]}"#,
        )
        .unwrap();
        assert_eq!(views.count, 120);
        assert_eq!(views.days.len(), 1);
        assert_eq!(views.days[0].timestamp, "2026-12-20T00:00:00Z");

        let clones: Traffic = serde_json::from_str(
            r#"{"count": 30, "uniques": 11, "clones": [{"timestamp": "2026-12-20T00:00:00Z", "count": 5, "uniques": 2}]}"#,
        )
        .unwrap();
        assert_eq!(clones.days[0].count, 5);

        let roundtrip: Traffic = serde_json::from_str(&serde_json::to_string(&views).unwrap()).unwrap();
        assert_eq!(roundtrip, views);

        let paths: Vec<PopularPath> =
            serde_json::from_str(r#"[{"path": "/acme/rocket", "title": "acme/rocket", "count": 88, "uniques": 34}]"#)
                .unwrap();
        assert_eq!(paths[0].path, "/acme/rocket");

        let refs: Vec<Referrer> =
            serde_json::from_str(r#"[{"referrer": "github.com", "count": 51, "uniques": 22}]"#).unwrap();
        assert_eq!(refs[0].referrer, "github.com");
    }

    #[test]
    fn community_profile() {
        let profile: Community = serde_json::from_str(
            r#"{
                "health_percentage": 71,
                "description": "High-thrust propulsion control",
                "documentation": null,
                "files": {
                    "code_of_conduct": null,
                    "contributing": {"html_url": "https://github.com/acme/rocket/blob/main/CONTRIBUTING.md"},
                    "license": {"key": "mit", "name": "MIT License", "html_url": "https://github.com/acme/rocket/blob/main/LICENSE"},
                    "readme": {"html_url": "https://github.com/acme/rocket/blob/main/README.md"}
                }
            }"#,
        )
        .unwrap();
        assert_eq!(profile.health_percentage, 71);
        assert!(profile.files.code_of_conduct.is_none());
        assert_eq!(profile.files.license.as_ref().unwrap().key.as_deref(), Some("mit"));
        assert!(profile.files.readme.is_some());
    }

    #[test]
    fn sbom_wrapped_and_bare() {
        let doc = r#"{
            "spdxVersion": "SPDX-2.3",
            "SPDXID": "SPDXRef-DOCUMENT",
            "documentDescribes": ["SPDXRef-root"],
            "packages": [
                {
                    "SPDXID": "SPDXRef-root",
                    "name": "com.github.acme/rocket",
                    "versionInfo": "main",
                    "licenseConcluded": "MIT"
                },
                {
                    "SPDXID": "SPDXRef-z",
                    "name": "zeta",
                    "versionInfo": "1.0.0",
                    "licenseConcluded": "NOASSERTION",
                    "licenseDeclared": "Apache-2.0",
                    "externalRefs": [{"referenceType": "purl", "referenceLocator": "pkg:npm/%40a/b@1"}]
                },
                {
                    "SPDXID": "SPDXRef-a",
                    "name": "alpha",
                    "versionInfo": "2.0.0",
                    "licenseConcluded": "NOASSERTION",
                    "licenseDeclared": "NOASSERTION",
                    "externalRefs": [{"referenceType": "purl", "referenceLocator": "pkg:cargo/x"}]
                },
                {
                    "SPDXID": "SPDXRef-act",
                    "name": "actions/checkout",
                    "versionInfo": "4",
                    "licenseConcluded": "MIT",
                    "externalRefs": [{"referenceType": "purl", "referenceLocator": "pkg:githubactions/actions/checkout@4"}]
                }
            ],
            "relationships": [
                {"spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES", "relatedSpdxElement": "SPDXRef-root"},
                {"spdxElementId": "SPDXRef-root", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": "SPDXRef-z"},
                {"spdxElementId": "SPDXRef-root", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": "SPDXRef-act"},
                {"spdxElementId": "SPDXRef-z", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": "SPDXRef-a"}
            ]
        }"#;

        let bare = Sbom::parse(doc).unwrap();
        let wrapped = Sbom::parse(&format!(r#"{{"sbom": {doc}}}"#)).unwrap();
        assert_eq!(bare, wrapped);

        let deps = bare.dependencies();
        assert_eq!(deps.len(), 3);
        // Direct dependencies first, sorted by name, then transitive.
        assert_eq!(deps[0].package.name, "actions/checkout");
        assert!(deps[0].direct);
        assert_eq!(deps[0].package.ecosystem(), "actions");
        assert_eq!(deps[0].package.license, "MIT");

        assert_eq!(deps[1].package.name, "zeta");
        assert!(deps[1].direct);
        assert_eq!(deps[1].package.ecosystem(), "npm");
        assert_eq!(deps[1].package.license, "Apache-2.0");

        assert_eq!(deps[2].package.name, "alpha");
        assert!(!deps[2].direct);
        assert_eq!(deps[2].package.ecosystem(), "cargo");
        assert_eq!(deps[2].package.license, "");

        assert!(Sbom::parse("not json").is_none());
        assert!(Sbom::parse(r#"{"sbom": null}"#).is_none());
    }
}
