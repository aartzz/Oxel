//! Installation examples for the newest release, with names safe to paste.
use github::packages::{PackageKind, PackageVersion};

pub fn commands(
    kind: PackageKind,
    owner: &str,
    repo: Option<&str>,
    name: &str,
    versions: &[PackageVersion],
) -> Vec<String> {
    let safe = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/@+-".contains(&b));
    let Some(first) = versions.first() else { return vec![] };
    let version = &first.name;
    let digest = kind == PackageKind::Container
        && version.strip_prefix("sha256:").is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()));
    if !safe(owner) || !safe(name) || (!safe(version) && !digest) {
        return vec![];
    }
    let lower = owner.to_ascii_lowercase();
    match kind {
        PackageKind::Container | PackageKind::Docker => {
            let tag = versions
                .iter()
                .filter(|v| v.tags().is_some_and(|t| !t.is_empty()))
                .max_by_key(|v| &v.created_at)
                .and_then(|v| v.tags()?.first());
            let suffix = match tag {
                Some(t) if safe(t) => format!(":{t}"),
                Some(_) => return vec![],
                None if kind == PackageKind::Container => format!("@{version}"),
                None => format!(":{version}"),
            };
            if kind == PackageKind::Container {
                vec![format!("docker pull ghcr.io/{lower}/{name}{suffix}")]
            } else if let Some(repo) = repo.filter(|r| safe(r)) {
                vec![format!("docker pull docker.pkg.github.com/{owner}/{repo}/{name}{suffix}")]
            } else {
                vec![]
            }
        }
        PackageKind::Npm => {
            let package = format!("@{lower}/{name}");
            vec![format!("npm install {package}@{version}"), format!(r#""{package}": "{version}""#)]
        }
        PackageKind::Maven => {
            let Some((group, artifact)) = name.rsplit_once('.') else { return vec![] };
            vec![format!(
                "<dependency>\n  <groupId>{group}</groupId>\n  <artifactId>{artifact}</artifactId>\n  <version>{version}</version>\n</dependency>"
            )]
        }
        PackageKind::RubyGems => vec![
            format!(r#"gem install {name} --version "{version}""#),
            format!("source \"https://rubygems.pkg.github.com/{owner}\" do\n  gem \"{name}\", \"{version}\"\nend"),
        ],
        PackageKind::NuGet => vec![format!("dotnet add PROJECT package {name} --version {version}")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PackageKind::*;
    #[test]
    fn each_registry_uses_its_own_install_syntax() {
        let run = |kind, name: &str| {
            commands(kind, "Moon", Some("cli"), name, &[PackageVersion { name: "1.2".into(), ..Default::default() }])
        };
        assert_eq!(run(Docker, "base"), ["docker pull docker.pkg.github.com/Moon/cli/base:1.2"]);
        assert_eq!(run(Npm, "base"), ["npm install @moon/base@1.2", r#""@moon/base": "1.2""#]);
        assert!(
            run(Maven, "com.example.app.base")[0]
                .contains("<groupId>com.example.app</groupId>\n  <artifactId>base</artifactId>")
        );
        assert_eq!(run(RubyGems, "base")[0], r#"gem install base --version "1.2""#);
        assert!(run(RubyGems, "base")[1].contains("rubygems.pkg.github.com/Moon"));
        assert_eq!(run(NuGet, "base"), ["dotnet add PROJECT package base --version 1.2"]);
        for kind in PackageKind::ALL {
            assert!(run(kind, "bad; echo").is_empty())
        }
    }
    #[test]
    fn an_image_uses_the_newest_tag_or_the_digest() {
        let mut versions = vec![PackageVersion { name: "sha256:abcd".into(), ..Default::default() }];
        let run = |versions: &[_]| commands(Container, "Moon", None, "cli/base", versions);
        assert_eq!(run(&versions), ["docker pull ghcr.io/moon/cli/base@sha256:abcd"]);
        versions
            .push(serde_json::from_value(serde_json::json!({"metadata":{"container":{"tags":["latest"]}}})).unwrap());
        assert_eq!(run(&versions), ["docker pull ghcr.io/moon/cli/base:latest"]);
    }
}
