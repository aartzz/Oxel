//! Saving a file, or a whole repository as a zip, to a folder of this Mac.

use std::path::{Path, PathBuf};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use github::{ApiError, Client};
use serde_json::Value;

use crate::{Engine, code::encode_path};

/// What to save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    /// A file by the id of its content. GitHub has these up to 100 MB.
    Blob { repo: String, sha: String },
    /// Everything at `rev`, or on the default branch if it's empty.
    Zip { repo: String, rev: String },
}

/// A name in `folder` that isn't taken: `a.txt`, then `a 2.txt`.
pub fn free_name(folder: &Path, name: &str) -> PathBuf {
    let name = name.replace(['/', ':', '\0'], "-");
    let first = folder.join(&name);
    if !first.exists() {
        return first;
    }
    let (stem, end) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name.as_str(), ""),
    };
    (2..).map(|n| folder.join(format!("{stem} {n}{end}"))).find(|p| !p.exists()).unwrap_or(first)
}

impl Saved {
    fn save(&self, client: &Client, to: &Path) -> Result<(), ApiError> {
        match self {
            Self::Zip { repo, rev } => {
                let rev = if rev.is_empty() { String::new() } else { format!("/{}", encode_path(rev)) };
                client.download(&format!("/repos/{repo}/zipball{rev}"), to)
            }
            Self::Blob { repo, sha } => {
                let blob: Value = client.get(&format!("/repos/{repo}/git/blobs/{sha}"))?;
                let text: String = blob["content"].as_str().unwrap_or_default().split_ascii_whitespace().collect();
                let bytes = BASE64_STANDARD
                    .decode(text)
                    .map_err(|e| ApiError::Disk(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
                std::fs::write(to, bytes).map_err(ApiError::Disk)
            }
        }
    }
}

impl Engine {
    /// Saves it as `name` in `folder`, or as `name 2`. The answer is where it went, or why it didn't.
    pub fn save(
        &self,
        account: u64,
        what: Saved,
        folder: PathBuf,
        name: &str,
    ) -> async_channel::Receiver<Result<PathBuf, String>> {
        let (tell, answer) = async_channel::bounded(1);
        let (client, name) = (self.inner.client(account), name.to_string());
        std::thread::spawn(move || {
            let to = free_name(&folder, &name);
            let result = match client {
                Some(client) => what.save(&client, &to).map(|()| to).map_err(|e| e.to_string()),
                None => Err(ApiError::SignedOut.to_string()),
            };
            let _ = tell.send_blocking(result);
        });
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_never_replaces_another() {
        let dir = tempfile::tempdir().unwrap();
        let name = |name: &str| free_name(dir.path(), name).file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(name("a.tar.gz"), "a.tar.gz");
        for taken in ["a.txt", "a 2.txt", ".env", "LICENSE"] {
            std::fs::write(dir.path().join(taken), "").unwrap();
        }
        assert_eq!(name("a.txt"), "a 3.txt");
        assert_eq!(name(".env"), ".env 2");
        assert_eq!(name("LICENSE"), "LICENSE 2");
        assert_eq!(name("../../b"), "..-..-b");
    }
}
