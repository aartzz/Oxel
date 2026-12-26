//! Account settings models from GitHub's REST API: emails, SSH keys, signing keys, GPG keys and
//! blocked people. Every field has a default so a missing or null field never breaks a page.

use serde::{Deserialize, Deserializer, Serialize};

fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

/// One email address of the signed-in account (`GET /user/emails`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Email {
    #[serde(deserialize_with = "or_default")]
    pub email: String,
    #[serde(deserialize_with = "or_default")]
    pub primary: bool,
    #[serde(deserialize_with = "or_default")]
    pub verified: bool,
    /// `"public"`, `"private"`, or `None` for non-primary addresses.
    pub visibility: Option<String>,
}

/// An SSH authentication key (`GET /user/keys`) or SSH signing key (`GET /user/ssh_signing_keys`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SshKey {
    #[serde(deserialize_with = "or_default")]
    pub id: u64,
    #[serde(deserialize_with = "or_default")]
    pub key: String,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    #[serde(deserialize_with = "or_default")]
    pub created_at: String,
    pub last_used: Option<String>,
    pub read_only: Option<bool>,
    pub verified: Option<bool>,
}

/// An email address bound to a GPG key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpgEmail {
    #[serde(deserialize_with = "or_default")]
    pub email: String,
    #[serde(deserialize_with = "or_default")]
    pub verified: bool,
}

/// A subkey of a GPG key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpgSubkey {
    #[serde(deserialize_with = "or_default")]
    pub id: u64,
    #[serde(deserialize_with = "or_default")]
    pub key_id: String,
}

/// A GPG key of the signed-in account (`GET /user/gpg_keys`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpgKey {
    #[serde(deserialize_with = "or_default")]
    pub id: u64,
    pub name: Option<String>,
    pub primary_key_id: Option<u64>,
    #[serde(deserialize_with = "or_default")]
    pub key_id: String,
    pub raw_key: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub public_key: String,
    #[serde(deserialize_with = "or_default")]
    pub emails: Vec<GpgEmail>,
    #[serde(deserialize_with = "or_default")]
    pub subkeys: Vec<GpgSubkey>,
    #[serde(deserialize_with = "or_default")]
    pub can_sign: bool,
    #[serde(deserialize_with = "or_default")]
    pub can_encrypt_comms: bool,
    #[serde(deserialize_with = "or_default")]
    pub can_encrypt_storage: bool,
    #[serde(deserialize_with = "or_default")]
    pub can_certify: bool,
    #[serde(deserialize_with = "or_default")]
    pub created_at: String,
    pub expires_at: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub revoked: bool,
}

impl GpgKey {
    /// Display title: the key's name if non-empty, otherwise its key ID.
    pub fn shown_name(&self) -> &str {
        self.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&self.key_id)
    }
}

/// A person blocked by the signed-in account (`GET /user/blocks`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockedUser {
    #[serde(deserialize_with = "or_default")]
    pub id: u64,
    #[serde(deserialize_with = "or_default")]
    pub login: String,
    #[serde(deserialize_with = "or_default")]
    pub avatar_url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_null_fields_default_cleanly() {
        let email: Email = serde_json::from_str(r#"{"email": null, "primary": null}"#).unwrap();
        assert_eq!(email, Email::default());

        let key: SshKey = serde_json::from_str(r#"{"id": 7, "title": null, "last_used": null}"#).unwrap();
        assert_eq!(key.id, 7);
        assert!(key.title.is_empty());
        assert!(key.last_used.is_none());

        let gpg: GpgKey =
            serde_json::from_str(r#"{"id": 9, "key_id": "ABCD1234", "name": null, "emails": null}"#).unwrap();
        assert_eq!(gpg.shown_name(), "ABCD1234");
        assert!(gpg.emails.is_empty());

        let blocked: BlockedUser = serde_json::from_str(r#"{"login": "spammer", "avatar_url": null}"#).unwrap();
        assert_eq!(blocked.login, "spammer");
        assert!(blocked.avatar_url.is_empty());
    }
}
