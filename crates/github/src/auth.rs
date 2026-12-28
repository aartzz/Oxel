//! Sign-in with GitHub's device flow. No client secret is involved.

use std::{
    fmt,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Oxel's OAuth App. Public by design.
pub const CLIENT_ID: &str = "Ov23liHAlVrrrbfTHUoZ";
/// `read:user` makes GitHub name the private repositories someone contributed to.
/// `project` reads and edits GitHub Projects, `gist` is for gists, and `user:follow`
/// is for following people.
pub const SCOPES: &str = "repo notifications read:org read:user project gist user:follow workflow read:packages";

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("GitHub can't be reached. Check your internet connection")]
    Network(#[from] ureq::Error),
    #[error("GitHub refused: {0}")]
    Refused(String),
    #[error("the code expired before it was approved")]
    Expired,
    #[error("the sign-in was declined")]
    Declined,
}

#[derive(Clone, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

/// One account's tokens, kept as a single Keychain item so they never get out of step.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    /// Unix seconds. `None` means the token doesn't expire.
    pub expires_at: Option<u64>,
    pub scopes: String,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("expires_at", &self.expires_at)
            .field("scopes", &self.scopes)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    scope: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
    interval: Option<u64>,
}

pub enum Poll {
    Done(Tokens),
    Wait(Duration),
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub struct AuthClient {
    agent: ureq::Agent,
    base: String,
}

impl Default for AuthClient {
    fn default() -> Self {
        Self::new("https://github.com")
    }
}

impl AuthClient {
    pub fn new(base: impl Into<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent("Oxel")
            .build()
            .into();
        Self { agent, base: base.into() }
    }

    fn post<T: DeserializeOwned>(&self, path: &str, form: &[(&str, &str)]) -> Result<T, AuthError> {
        let mut reply = self
            .agent
            .post(format!("{}{path}", self.base))
            .header("Accept", "application/json")
            .send_form(form.iter().copied())?;
        Ok(reply.body_mut().read_json()?)
    }

    /// Asks for `SCOPES` and whatever else a feature needs.
    pub fn start(&self, extra: &[String]) -> Result<DeviceCode, AuthError> {
        let scopes = extra.iter().fold(SCOPES.to_string(), |all, scope| format!("{all} {scope}"));
        self.post("/login/device/code", &[("client_id", CLIENT_ID), ("scope", &scopes)])
    }

    /// Asks once whether the code was approved. `interval` is the wait GitHub last asked for.
    pub fn poll(&self, code: &DeviceCode, interval: Duration) -> Result<Poll, AuthError> {
        let reply: TokenReply = self.post(
            "/login/oauth/access_token",
            &[
                ("client_id", CLIENT_ID),
                ("device_code", &code.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        match reply.error.as_deref() {
            Some("authorization_pending") => Ok(Poll::Wait(interval)),
            Some("slow_down") => {
                Ok(Poll::Wait(reply.interval.map_or(interval + Duration::from_secs(5), Duration::from_secs)))
            }
            Some("expired_token") => Err(AuthError::Expired),
            Some("access_denied") => Err(AuthError::Declined),
            _ => reply.into_tokens().map(Poll::Done),
        }
    }

    /// Whose tokens these are.
    pub fn user(&self, tokens: &Tokens, api: &str) -> Result<crate::models::User, AuthError> {
        let mut reply = self
            .agent
            .get(format!("{api}/user"))
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", format!("Bearer {}", tokens.access))
            .call()?;
        if reply.status() != 200 {
            return Err(AuthError::Refused(format!("it answered {} for the new sign-in", reply.status())));
        }
        Ok(reply.body_mut().read_json()?)
    }

    /// Ends the old tokens at once, so save the result before using it.
    pub fn renew(&self, refresh: &str) -> Result<Tokens, AuthError> {
        let reply: TokenReply = self.post(
            "/login/oauth/access_token",
            &[("client_id", CLIENT_ID), ("grant_type", "refresh_token"), ("refresh_token", refresh)],
        )?;
        reply.into_tokens()
    }
}

impl TokenReply {
    fn into_tokens(self) -> Result<Tokens, AuthError> {
        match self.access_token {
            Some(access) => Ok(Tokens {
                access,
                refresh: self.refresh_token,
                expires_at: self.expires_in.map(|s| now().saturating_add(s)),
                scopes: self.scope.unwrap_or_default(),
            }),
            None => Err(AuthError::Refused(
                self.error_description.or(self.error).unwrap_or_else(|| "no token in the reply".into()),
            )),
        }
    }
}

#[test]
fn debug_keeps_both_tokens_private() {
    let tokens = Tokens {
        access: "private-access".into(),
        refresh: Some("private-refresh".into()),
        expires_at: None,
        scopes: String::new(),
    };
    for shown in [format!("{tokens:?}"), format!("{tokens:#?}")] {
        assert!(!shown.contains("private-access"));
        assert!(!shown.contains("private-refresh"));
    }
}
