//! Account settings sync: emails, SSH keys, SSH signing keys, GPG keys and blocked people.
//!
//! Each area requires its own OAuth scope and is fetched independently so a missing permission in
//! one section never blocks the others. Email addresses are private and never appear in URLs,
//! logs, error text or outbox labels.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Want, patch::Pages, wants};

/// Scope for emails and blocked people.
pub const SCOPE_USER: &str = "user";
/// Scope for SSH authentication keys.
pub const SCOPE_SSH: &str = "admin:public_key";
/// Scope for SSH signing keys.
pub const SCOPE_SIGNING: &str = "admin:ssh_signing_key";
/// Scope for GPG keys.
pub const SCOPE_GPG: &str = "admin:gpg_key";

pub fn emails() -> Want {
    Want::rest("/user/emails?per_page=100")
}

pub fn ssh_keys() -> Want {
    Want::rest("/user/keys?per_page=100")
}

pub fn signing_keys() -> Want {
    Want::rest("/user/ssh_signing_keys?per_page=100")
}

pub fn gpg_keys() -> Want {
    Want::rest("/user/gpg_keys?per_page=100")
}

pub fn blocks() -> Want {
    Want::rest("/user/blocks?per_page=100")
}

/// Changes to account settings sent through the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "account_op", rename_all = "snake_case")]
pub enum AccountChange {
    AddEmail { email: String },
    DeleteEmail { email: String },
    SetEmailVisibility { visibility: String },
    AddSshKey { title: String, key: String },
    DeleteSshKey { id: u64 },
    AddSigningKey { title: String, key: String },
    DeleteSigningKey { id: u64 },
    AddGpgKey { name: String, armored_public_key: String },
    DeleteGpgKey { id: u64 },
    BlockUser { login: String },
    UnblockUser { login: String },
}

/// Removes any email address from an error message before showing it on screen.
pub fn redact_email_error(error: &str, email: Option<&str>) -> String {
    let mut cleaned = error.to_owned();
    if let Some(addr) = email
        && !addr.is_empty()
    {
        cleaned = replace_case_insensitive(&cleaned, addr, "that address");
    }
    // Also scrub any other email-like token GitHub may echo back.
    let words: Vec<String> = cleaned
        .split_whitespace()
        .map(|w| {
            let trimmed = w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '.' | ';' | '(' | ')' | '<' | '>'));
            if let Some((local, domain)) = trimmed.split_once('@')
                && !local.is_empty()
                && domain.contains('.')
            {
                w.replace(trimmed, "that address")
            } else {
                w.to_owned()
            }
        })
        .collect();
    words.join(" ")
}

fn replace_case_insensitive(haystack: &str, needle: &str, with: &str) -> String {
    let lower_h = haystack.to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut start = 0;
    while let Some(pos) = lower_h[start..].find(&lower_n) {
        out.push_str(&haystack[start..start + pos]);
        out.push_str(with);
        start += pos + needle.len();
    }
    out.push_str(&haystack[start..]);
    out
}

impl AccountChange {
    pub(crate) fn apply(&self, pages: &mut Pages) -> store::Result<()> {
        match self {
            Self::AddEmail { email } => pages.patch(&emails(), |doc| {
                if let Some(arr) = doc.as_array_mut() {
                    let exists = arr.iter().any(|item| {
                        item.get("email").and_then(Value::as_str).is_some_and(|e| e.eq_ignore_ascii_case(email))
                    });
                    if !exists {
                        arr.push(json!({
                            "email": email,
                            "primary": false,
                            "verified": false,
                            "visibility": Value::Null,
                        }));
                    }
                }
            }),
            Self::DeleteEmail { email } => pages.patch(&emails(), |doc| {
                if let Some(arr) = doc.as_array_mut() {
                    arr.retain(|item| {
                        let is_primary = item.get("primary").and_then(Value::as_bool).unwrap_or(false);
                        let matches =
                            item.get("email").and_then(Value::as_str).is_some_and(|e| e.eq_ignore_ascii_case(email));
                        is_primary || !matches
                    });
                }
            }),
            Self::SetEmailVisibility { visibility } => pages.patch(&emails(), |doc| {
                if let Some(arr) = doc.as_array_mut() {
                    for item in arr {
                        if item.get("primary").and_then(Value::as_bool).unwrap_or(false) {
                            item["visibility"] = json!(visibility);
                        }
                    }
                }
            }),
            // GitHub assigns the id for new keys, so we wait for the refetch after creation.
            Self::AddSshKey { .. } | Self::AddSigningKey { .. } | Self::AddGpgKey { .. } => Ok(()),
            Self::DeleteSshKey { id } => remove_by_id(pages, &ssh_keys(), *id),
            Self::DeleteSigningKey { id } => remove_by_id(pages, &signing_keys(), *id),
            Self::DeleteGpgKey { id } => remove_by_id(pages, &gpg_keys(), *id),
            Self::BlockUser { login } => pages.patch(&blocks(), |doc| {
                if let Some(arr) = doc.as_array_mut() {
                    let exists = arr.iter().any(|item| {
                        item.get("login").and_then(Value::as_str).is_some_and(|l| l.eq_ignore_ascii_case(login))
                    });
                    if !exists {
                        arr.push(json!({ "id": 0, "login": login, "avatar_url": "" }));
                    }
                }
            }),
            Self::UnblockUser { login } => pages.patch(&blocks(), |doc| {
                if let Some(arr) = doc.as_array_mut() {
                    arr.retain(|item| {
                        item.get("login").and_then(Value::as_str).is_none_or(|l| !l.eq_ignore_ascii_case(login))
                    });
                }
            }),
        }
    }

    pub(crate) fn send(&self, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::AddEmail { email } => {
                client.write(Method::POST, "/user/emails", Some(&json!({ "emails": [email] }))).map(drop)
            }
            Self::DeleteEmail { email } => {
                client.write(Method::DELETE, "/user/emails", Some(&json!({ "emails": [email] }))).map(drop)
            }
            Self::SetEmailVisibility { visibility } => client
                .write(Method::PATCH, "/user/email/visibility", Some(&json!({ "visibility": visibility })))
                .map(drop),
            Self::AddSshKey { title, key } => {
                client.write(Method::POST, "/user/keys", Some(&json!({ "title": title, "key": key }))).map(drop)
            }
            Self::DeleteSshKey { id } => client.write(Method::DELETE, &format!("/user/keys/{id}"), None).map(drop),
            Self::AddSigningKey { title, key } => client
                .write(Method::POST, "/user/ssh_signing_keys", Some(&json!({ "title": title, "key": key })))
                .map(drop),
            Self::DeleteSigningKey { id } => {
                client.write(Method::DELETE, &format!("/user/ssh_signing_keys/{id}"), None).map(drop)
            }
            Self::AddGpgKey { name, armored_public_key } => client
                .write(
                    Method::POST,
                    "/user/gpg_keys",
                    Some(&json!({ "name": name, "armored_public_key": armored_public_key })),
                )
                .map(drop),
            Self::DeleteGpgKey { id } => client.write(Method::DELETE, &format!("/user/gpg_keys/{id}"), None).map(drop),
            Self::BlockUser { login } => {
                client.write(Method::PUT, &format!("/user/blocks/{}", wants::encode(login)), None).map(drop)
            }
            Self::UnblockUser { login } => {
                client.write(Method::DELETE, &format!("/user/blocks/{}", wants::encode(login)), None).map(drop)
            }
        }
    }

    pub(crate) fn touches(&self) -> Vec<Want> {
        match self {
            Self::AddEmail { .. } | Self::DeleteEmail { .. } | Self::SetEmailVisibility { .. } => vec![emails()],
            Self::AddSshKey { .. } | Self::DeleteSshKey { .. } => vec![ssh_keys()],
            Self::AddSigningKey { .. } | Self::DeleteSigningKey { .. } => vec![signing_keys()],
            Self::AddGpgKey { .. } | Self::DeleteGpgKey { .. } => vec![gpg_keys()],
            Self::BlockUser { .. } | Self::UnblockUser { .. } => vec![blocks()],
        }
    }

    /// Adding is not repeatable: a lost answer must not add twice.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(
            self,
            Self::AddEmail { .. }
                | Self::AddSshKey { .. }
                | Self::AddSigningKey { .. }
                | Self::AddGpgKey { .. }
                | Self::BlockUser { .. }
        )
    }

    /// Deleting or unblocking is fine if GitHub says it is already gone.
    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(
            self,
            Self::DeleteEmail { .. }
                | Self::DeleteSshKey { .. }
                | Self::DeleteSigningKey { .. }
                | Self::DeleteGpgKey { .. }
                | Self::UnblockUser { .. }
        )
    }

    pub(crate) fn merge_into(&self, older: &Self) -> Option<Self> {
        match (self, older) {
            (Self::SetEmailVisibility { .. }, Self::SetEmailVisibility { .. }) => Some(self.clone()),
            _ => None,
        }
    }
}

fn remove_by_id(pages: &mut Pages, want: &Want, id: u64) -> store::Result<()> {
    pages.patch(want, |doc| {
        if let Some(arr) = doc.as_array_mut() {
            arr.retain(|item| item.get("id").and_then(Value::as_u64) != Some(id));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_is_not_repeatable_and_deleting_is_fine_if_gone() {
        assert!(!AccountChange::AddEmail { email: "a@b.example".into() }.repeatable());
        assert!(!AccountChange::AddSshKey { title: "k".into(), key: "ssh-ed25519 A".into() }.repeatable());
        assert!(!AccountChange::AddSigningKey { title: "k".into(), key: "ssh-ed25519 A".into() }.repeatable());
        assert!(!AccountChange::AddGpgKey { name: "g".into(), armored_public_key: "arm".into() }.repeatable());
        assert!(!AccountChange::BlockUser { login: "bad".into() }.repeatable());

        assert!(AccountChange::DeleteEmail { email: "a@b.example".into() }.fine_if_gone());
        assert!(AccountChange::DeleteSshKey { id: 1 }.fine_if_gone());
        assert!(AccountChange::DeleteSigningKey { id: 2 }.fine_if_gone());
        assert!(AccountChange::DeleteGpgKey { id: 3 }.fine_if_gone());
        assert!(AccountChange::UnblockUser { login: "bad".into() }.fine_if_gone());
        assert!(!AccountChange::AddEmail { email: "a@b.example".into() }.fine_if_gone());
    }

    #[test]
    fn redact_email_error_hides_addresses() {
        let msg = "GitHub answered 422: Email mona@acme.example is already in use";
        let clean = redact_email_error(msg, Some("mona@acme.example"));
        assert!(!clean.contains("mona@acme.example"));
        assert!(clean.contains("that address"));

        let other = "Failed for OTHER@sub.example.";
        let clean2 = redact_email_error(other, None);
        assert!(!clean2.contains("OTHER@sub.example"));
    }
}
