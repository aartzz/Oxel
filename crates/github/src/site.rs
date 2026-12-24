//! What GitHub says about a repository's website (Pages) and its autolinks.

use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Source {
    pub branch: String,
    /// `/` or `/docs`.
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Certificate {
    pub state: String,
    pub description: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Site {
    /// `built`, `building` or `errored`.
    pub status: Option<String>,
    pub cname: Option<String>,
    pub html_url: Option<String>,
    /// `legacy` for a branch, `workflow` for a workflow.
    pub build_type: Option<String>,
    pub source: Option<Source>,
    /// Whether everybody on the internet can open it.
    pub public: bool,
    pub https_enforced: bool,
    pub https_certificate: Option<Certificate>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BuildError {
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Build {
    pub status: String,
    pub error: BuildError,
    pub commit: Option<String>,
    pub created_at: String,
}

/// What GitHub found when it looked up a domain.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Domain {
    pub host: String,
    pub dns_resolves: bool,
    pub is_valid: bool,
    pub is_served_by_pages: Option<bool>,
    pub is_https_eligible: Option<bool>,
    pub reason: Option<String>,
    pub https_error: Option<String>,
    pub caa_error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Health {
    pub domain: Option<Domain>,
    /// With `www` in front, or without.
    pub alt_domain: Option<Domain>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Autolink {
    pub id: u64,
    pub key_prefix: String,
    pub url_template: String,
    pub is_alphanumeric: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_with_nulls_are_read() {
        let site: Site = serde_json::from_str(
            r#"{"url":"u","status":null,"cname":null,"custom_404":false,"public":true,"build_type":"workflow",
                "source":{"branch":"main","path":"/"}}"#,
        )
        .unwrap();
        assert!(site.public && !site.https_enforced && site.status.is_none());
        let build: Build =
            serde_json::from_str(r#"{"status":"built","error":{"message":null},"commit":"abc","pusher":null}"#)
                .unwrap();
        assert_eq!((build.error.message, build.commit.as_deref()), (None, Some("abc")));
        let health: Health =
            serde_json::from_str(r#"{"domain":{"host":"a.b","is_valid":true,"reason":null},"alt_domain":null}"#)
                .unwrap();
        assert!(health.domain.unwrap().is_valid);
        // Before it was published, GitHub's 404 is kept as `null`.
        assert_eq!(serde_json::from_str::<Option<Site>>("null").unwrap(), None);
    }
}
