//! Parsing, SHA256 fingerprinting and safe reading of local OpenSSH `.pub` files.
//!
//! Only regular files ending in `.pub` (and symlinks whose target also ends in `.pub`) up to 16 KB
//! are ever opened, and only a single valid public-key line whose base64 inner type matches its
//! prefix is accepted. Anything containing "PRIVATE KEY" is refused.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use sha2::{Digest, Sha256};

/// Maximum size of a `.pub` file we are willing to read.
pub const MAX_PUB_KEY_BYTES: u64 = 16 * 1024;

/// OpenSSH public key types accepted by GitHub.
const KNOWN_TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ssh-dss",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

/// A validated single-line OpenSSH public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPubKey {
    pub key_type: String,
    pub comment: String,
    pub fingerprint: String,
    /// Single trimmed line safe to send to GitHub.
    pub line: String,
}

/// A local `.pub` key found in an SSH directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPubKey {
    pub file_name: String,
    pub key_type: String,
    pub comment: String,
    pub fingerprint: String,
    /// The single-line public key content from the `.pub` file.
    pub content: String,
}

/// Default `~/.ssh` folder for this user, used by the UI; tests pass a temporary directory instead.
pub fn default_ssh_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".ssh"))
}

/// Computes the `SHA256:...` fingerprint of an OpenSSH public key line, matching `ssh-keygen -lf`.
pub fn ssh_fingerprint(key: &str) -> Option<String> {
    parse_public_key(key).map(|parsed| parsed.fingerprint)
}

/// Parses and validates a single OpenSSH public key line.
///
/// Refuses multi-line content, anything containing `"PRIVATE KEY"`, unknown key types, invalid
/// base64, or a base64 blob whose inner wire type does not match the outer key type.
pub fn parse_public_key(raw: &str) -> Option<ParsedPubKey> {
    if raw.to_ascii_uppercase().contains("PRIVATE KEY") {
        return None;
    }
    let line = raw.trim_end_matches(['\r', '\n']);
    if line.is_empty() || line.contains(['\n', '\r']) {
        return None;
    }
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let (key_type, rest) = split_first_word(line)?;
    if !KNOWN_TYPES.contains(&key_type) {
        return None;
    }
    let (b64, comment) = match split_first_word(rest) {
        Some((b64, tail)) => (b64, tail.trim()),
        None => (rest, ""),
    };
    if b64.is_empty() {
        return None;
    }
    let blob = STANDARD.decode(b64).ok()?;
    if !inner_type_matches(&blob, key_type) {
        return None;
    }
    let digest = Sha256::digest(&blob);
    let fingerprint = format!("SHA256:{}", STANDARD_NO_PAD.encode(digest));
    Some(ParsedPubKey {
        key_type: key_type.to_owned(),
        comment: comment.to_owned(),
        fingerprint,
        line: line.to_owned(),
    })
}

fn split_first_word(s: &str) -> Option<(&str, &str)> {
    let idx = s.find(|c: char| c.is_ascii_whitespace())?;
    let first = &s[..idx];
    let rest = s[idx..].trim_start_matches(|c: char| c.is_ascii_whitespace());
    if first.is_empty() || rest.is_empty() {
        return None;
    }
    Some((first, rest))
}

/// Checks OpenSSH wire format: 4-byte big-endian length followed by the key type string and key data.
fn inner_type_matches(blob: &[u8], expected: &str) -> bool {
    if blob.len() < 4 {
        return false;
    }
    let len = u32::from_be_bytes([blob[0], blob[1], blob[2], blob[3]]) as usize;
    let Some(end) = 4usize.checked_add(len) else {
        return false;
    };
    // Must contain key material after the type prefix.
    if blob.len() <= end {
        return false;
    }
    &blob[4..end] == expected.as_bytes()
}

fn has_pub_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("pub")
}

/// Lists valid `.pub` keys in `dir` without ever opening any non-`.pub` file or private key.
pub fn list_local_pub_keys(dir: &Path) -> Vec<LocalPubKey> {
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut keys = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !has_pub_extension(&path) {
            continue;
        }
        let Ok(file_name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(parsed) = read_safe_pub_file(&path) else {
            continue;
        };
        keys.push(LocalPubKey {
            file_name,
            key_type: parsed.key_type,
            comment: parsed.comment,
            fingerprint: parsed.fingerprint,
            content: parsed.line,
        });
    }
    keys.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    keys
}

fn read_safe_pub_file(path: &Path) -> Option<ParsedPubKey> {
    if !has_pub_extension(path) {
        return None;
    }
    let meta = fs::symlink_metadata(path).ok()?;
    let target = if meta.file_type().is_symlink() {
        let resolved = fs::canonicalize(path).ok()?;
        if !has_pub_extension(&resolved) {
            return None;
        }
        let target_meta = fs::metadata(&resolved).ok()?;
        if !target_meta.is_file() || target_meta.len() > MAX_PUB_KEY_BYTES {
            return None;
        }
        resolved
    } else if meta.is_file() {
        if meta.len() > MAX_PUB_KEY_BYTES {
            return None;
        }
        path.to_path_buf()
    } else {
        return None;
    };

    let file = fs::File::open(&target).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_PUB_KEY_BYTES + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > MAX_PUB_KEY_BYTES {
        return None;
    }
    let text = String::from_utf8(buf).ok()?;
    parse_public_key(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn rejects_private_keys_and_malformed_lines() {
        assert!(parse_public_key("-----BEGIN OPENSSH PRIVATE KEY-----\nabc").is_none());
        assert!(parse_public_key("ssh-ed25519 AAAA PRIVATE KEY").is_none());
        assert!(parse_public_key("unknown-type AAAA").is_none());
        assert!(parse_public_key("ssh-ed25519 not-valid-base64!!!").is_none());
        // Valid base64 whose inner wire type is ssh-rsa, not ssh-ed25519.
        let mut wrong = Vec::new();
        wrong.extend_from_slice(&(7u32).to_be_bytes());
        wrong.extend_from_slice(b"ssh-rsa");
        wrong.extend_from_slice(&[1, 2, 3, 4]);
        let line = format!("ssh-ed25519 {}", STANDARD.encode(&wrong));
        assert!(parse_public_key(&line).is_none());
        // Valid wire type but multi-line.
        let mut good = Vec::new();
        good.extend_from_slice(&(11u32).to_be_bytes());
        good.extend_from_slice(b"ssh-ed25519");
        good.extend_from_slice(&[1, 2, 3, 4]);
        let two_lines = format!("ssh-ed25519 {}\nssh-ed25519 {}", STANDARD.encode(&good), STANDARD.encode(&good));
        assert!(parse_public_key(&two_lines).is_none());
    }

    #[test]
    fn fingerprint_matches_ssh_keygen_and_filters_unsafe_files() {
        let dir = tempfile::tempdir().unwrap();
        let key_path = dir.path().join("id_ed25519");
        let status = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "mona@mac.example", "-f"])
            .arg(&key_path)
            .status()
            .expect("ssh-keygen must be available");
        assert!(status.success());

        // Compare our SHA256 fingerprint against `ssh-keygen -lf`.
        let pub_path = dir.path().join("id_ed25519.pub");
        let out = Command::new("ssh-keygen").args(["-lf"]).arg(&pub_path).output().unwrap();
        assert!(out.status.success());
        let expected_fp = String::from_utf8_lossy(&out.stdout).split_whitespace().nth(1).unwrap().to_owned();
        assert!(expected_fp.starts_with("SHA256:"));

        // Put a private key disguised as x.pub: must be refused.
        let private_bytes = fs::read(&key_path).unwrap();
        fs::write(dir.path().join("x.pub"), &private_bytes).unwrap();

        // Put an oversized .pub file (> 16 KB): must be refused.
        fs::write(dir.path().join("huge.pub"), vec![b'A'; (MAX_PUB_KEY_BYTES + 10) as usize]).unwrap();

        // Only the public key alias should be listed. Windows can require a privilege for symlinks.
        let link = |source: &Path, name: &str| {
            let alias = dir.path().join(name);
            #[cfg(unix)]
            std::os::unix::fs::symlink(source, alias).unwrap();
            #[cfg(windows)]
            if let Err(error) = std::os::windows::fs::symlink_file(source, &alias) {
                assert_eq!(error.raw_os_error(), Some(1314), "{error}");
                fs::hard_link(source, alias).unwrap();
            }
        };
        link(&key_path, "leak.pub");
        link(&pub_path, "alias.pub");

        let found = list_local_pub_keys(dir.path());
        let names: Vec<&str> = found.iter().map(|k| k.file_name.as_str()).collect();
        assert_eq!(names, vec!["alias.pub", "id_ed25519.pub"]);
        for key in found {
            assert_eq!(key.fingerprint, expected_fp);
            assert_eq!(key.comment, "mona@mac.example");
            assert_eq!(key.key_type, "ssh-ed25519");
        }
    }
}
