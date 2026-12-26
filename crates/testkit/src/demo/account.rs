//! Demo GitHub state and REST handlers for account settings: emails, SSH keys, signing keys,
//! GPG keys and blocked people. All addresses use `.example` and all keys are synthetic.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};

use super::{DemoState, data::ago};

const DAY: u64 = 86_400;

pub(crate) struct DemoAccount {
    pub emails: Vec<Value>,
    pub ssh_keys: Vec<Value>,
    pub signing_keys: Vec<Value>,
    pub gpg_keys: Vec<Value>,
    pub next_key_id: u64,
}

fn synthetic_ed25519(seed: u8) -> String {
    let mut blob = Vec::with_capacity(51);
    blob.extend_from_slice(&(11u32).to_be_bytes());
    blob.extend_from_slice(b"ssh-ed25519");
    blob.extend_from_slice(&(32u32).to_be_bytes());
    for i in 0..32u8 {
        blob.push(seed.wrapping_mul(31).wrapping_add(i));
    }
    format!("ssh-ed25519 {}", BASE64_STANDARD.encode(&blob))
}

pub(crate) fn build() -> DemoAccount {
    DemoAccount {
        emails: vec![
            json!({
                "email": "mona@acme.example",
                "primary": true,
                "verified": true,
                "visibility": "private",
            }),
            json!({
                "email": "mona-alt@moonbase.example",
                "primary": false,
                "verified": true,
                "visibility": Value::Null,
            }),
            json!({
                "email": "mona-unverified@rocket.example",
                "primary": false,
                "verified": false,
                "visibility": Value::Null,
            }),
        ],
        ssh_keys: vec![
            json!({
                "id": 101,
                "key": synthetic_ed25519(1),
                "title": "Work MacBook",
                "created_at": ago(90 * DAY),
                "last_used": ago(2 * DAY),
                "read_only": false,
                "verified": true,
            }),
            json!({
                "id": 102,
                "key": synthetic_ed25519(2),
                "title": "Backup USB key",
                "created_at": ago(30 * DAY),
                "last_used": Value::Null,
                "read_only": false,
                "verified": true,
            }),
        ],
        signing_keys: vec![json!({
            "id": 201,
            "key": synthetic_ed25519(3),
            "title": "Work MacBook signing",
            "created_at": ago(45 * DAY),
            "last_used": Value::Null,
        })],
        gpg_keys: vec![json!({
            "id": 301,
            "name": "Mona GPG",
            "primary_key_id": Value::Null,
            "key_id": "3262EFF25BA0D270",
            "raw_key": Value::Null,
            "public_key": "mQINBGdemo...",
            "emails": [{"email": "mona@acme.example", "verified": true}],
            "subkeys": [],
            "can_sign": true,
            "can_encrypt_comms": true,
            "can_encrypt_storage": true,
            "can_certify": true,
            "created_at": ago(120 * DAY),
            "expires_at": Value::Null,
            "revoked": false,
        })],
        next_key_id: 500,
    }
}

pub(crate) fn handle(st: &mut DemoState, method: &str, segs: &[&str], body: &str) -> Option<(u16, Value)> {
    match (method, segs) {
        ("GET", ["user", "emails"]) => Some((200, Value::Array(st.account.emails.clone()))),
        ("POST", ["user", "emails"]) => {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let list = parsed.get("emails").and_then(Value::as_array);
            let Some(list) = list.filter(|a| !a.is_empty()) else {
                return Some((422, json!({ "message": "Validation Failed" })));
            };
            let mut added = Vec::new();
            for item in list {
                let addr = item.as_str().unwrap_or_default().trim();
                if addr.is_empty() || !addr.contains('@') || addr.eq_ignore_ascii_case("refuse@bad.example") {
                    return Some((422, json!({ "message": "Email is invalid or already taken" })));
                }
                if st.account.emails.iter().any(|e| e["email"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(addr))) {
                    return Some((422, json!({ "message": "Email is already in use" })));
                }
                let entry = json!({
                    "email": addr,
                    "primary": false,
                    "verified": false,
                    "visibility": Value::Null,
                });
                st.account.emails.push(entry.clone());
                added.push(entry);
            }
            Some((201, Value::Array(added)))
        }
        ("DELETE", ["user", "emails"]) => {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let list = parsed.get("emails").and_then(Value::as_array);
            let Some(list) = list.filter(|a| !a.is_empty()) else {
                return Some((422, json!({ "message": "Validation Failed" })));
            };
            for item in list {
                let addr = item.as_str().unwrap_or_default();
                if let Some(found) =
                    st.account.emails.iter().find(|e| e["email"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(addr)))
                {
                    if found["primary"].as_bool() == Some(true) {
                        return Some((422, json!({ "message": "Primary email cannot be deleted" })));
                    }
                } else {
                    return Some((404, json!({ "message": "Not Found" })));
                }
            }
            for item in list {
                let addr = item.as_str().unwrap_or_default();
                st.account.emails.retain(|e| e["email"].as_str().is_none_or(|s| !s.eq_ignore_ascii_case(addr)));
            }
            Some((204, Value::Null))
        }
        ("PATCH", ["user", "email", "visibility"]) => {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let vis = parsed.get("visibility").and_then(Value::as_str).unwrap_or_default();
            if !matches!(vis, "public" | "private") {
                return Some((422, json!({ "message": "Visibility must be public or private" })));
            }
            for e in &mut st.account.emails {
                if e["primary"].as_bool() == Some(true) {
                    e["visibility"] = json!(vis);
                }
            }
            Some((200, Value::Array(st.account.emails.clone())))
        }
        ("GET", ["user", "keys"]) => Some((200, Value::Array(st.account.ssh_keys.clone()))),
        ("POST", ["user", "keys"]) => {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let title = parsed.get("title").and_then(Value::as_str).unwrap_or_default().trim();
            let key = parsed.get("key").and_then(Value::as_str).unwrap_or_default().trim();
            if title.is_empty() || title == "refuse" || key.is_empty() || key.contains("PRIVATE KEY") {
                return Some((422, json!({ "message": "Key is invalid" })));
            }
            st.account.next_key_id += 1;
            let entry = json!({
                "id": st.account.next_key_id,
                "key": key,
                "title": title,
                "created_at": ago(0),
                "last_used": Value::Null,
                "read_only": false,
                "verified": true,
            });
            st.account.ssh_keys.push(entry.clone());
            Some((201, entry))
        }
        ("DELETE", ["user", "keys", id]) => {
            let id: u64 = id.parse().ok()?;
            let before = st.account.ssh_keys.len();
            st.account.ssh_keys.retain(|k| k["id"].as_u64() != Some(id));
            if st.account.ssh_keys.len() == before {
                Some((404, json!({ "message": "Not Found" })))
            } else {
                Some((204, Value::Null))
            }
        }
        ("GET", ["user", "ssh_signing_keys"]) => Some((200, Value::Array(st.account.signing_keys.clone()))),
        ("POST", ["user", "ssh_signing_keys"]) => {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let title = parsed.get("title").and_then(Value::as_str).unwrap_or_default().trim();
            let key = parsed.get("key").and_then(Value::as_str).unwrap_or_default().trim();
            if title.is_empty() || title == "refuse" || key.is_empty() || key.contains("PRIVATE KEY") {
                return Some((422, json!({ "message": "Signing key is invalid" })));
            }
            st.account.next_key_id += 1;
            let entry = json!({
                "id": st.account.next_key_id,
                "key": key,
                "title": title,
                "created_at": ago(0),
                "last_used": Value::Null,
            });
            st.account.signing_keys.push(entry.clone());
            Some((201, entry))
        }
        ("DELETE", ["user", "ssh_signing_keys", id]) => {
            let id: u64 = id.parse().ok()?;
            let before = st.account.signing_keys.len();
            st.account.signing_keys.retain(|k| k["id"].as_u64() != Some(id));
            if st.account.signing_keys.len() == before {
                Some((404, json!({ "message": "Not Found" })))
            } else {
                Some((204, Value::Null))
            }
        }
        ("GET", ["user", "gpg_keys"]) => Some((200, Value::Array(st.account.gpg_keys.clone()))),
        ("POST", ["user", "gpg_keys"]) => {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let name = parsed.get("name").and_then(Value::as_str).unwrap_or_default().trim();
            let armored = parsed.get("armored_public_key").and_then(Value::as_str).unwrap_or_default().trim();
            if name == "refuse" || !armored.contains("BEGIN PGP PUBLIC KEY BLOCK") || armored.contains("PRIVATE KEY") {
                return Some((422, json!({ "message": "GPG key is invalid" })));
            }
            st.account.next_key_id += 1;
            let id = st.account.next_key_id;
            let entry = json!({
                "id": id,
                "name": if name.is_empty() { Value::Null } else { json!(name) },
                "primary_key_id": Value::Null,
                "key_id": format!("{id:016X}"),
                "raw_key": Value::Null,
                "public_key": armored,
                "emails": [],
                "subkeys": [],
                "can_sign": true,
                "can_encrypt_comms": false,
                "can_encrypt_storage": false,
                "can_certify": true,
                "created_at": ago(0),
                "expires_at": Value::Null,
                "revoked": false,
            });
            st.account.gpg_keys.push(entry.clone());
            Some((201, entry))
        }
        ("DELETE", ["user", "gpg_keys", id]) => {
            let id: u64 = id.parse().ok()?;
            let before = st.account.gpg_keys.len();
            st.account.gpg_keys.retain(|k| k["id"].as_u64() != Some(id));
            if st.account.gpg_keys.len() == before {
                Some((404, json!({ "message": "Not Found" })))
            } else {
                Some((204, Value::Null))
            }
        }
        ("GET", ["user", "blocks"]) => {
            let mut list: Vec<String> = st.blocked.iter().cloned().collect();
            list.sort();
            let users: Vec<Value> = list
                .into_iter()
                .enumerate()
                .map(|(i, login)| json!({ "id": 900 + i as u64, "login": login, "avatar_url": "" }))
                .collect();
            Some((200, Value::Array(users)))
        }
        _ => None,
    }
}
