//! Avatars and pictures, kept as files. Links to private images expire, files don't.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use store::Change;

use crate::{Engine, Inner};

const MAX_BYTES: u64 = 20 << 20;

#[derive(Default)]
pub(crate) struct Images {
    /// `None` while downloading, or when it failed.
    known: HashMap<(u64, String), Option<Arc<Path>>>,
    queue: VecDeque<(u64, String)>,
}

impl Engine {
    /// The file with this image. Starts a download and returns `None` if there isn't one
    /// yet. [`Change::Image`] tells when to ask again.
    pub fn image(&self, account: u64, url: &str) -> Option<Arc<Path>> {
        let id = (account, url.to_string());
        let mut state = self.inner.state();
        if let Some(known) = state.images.known.get(&id) {
            return known.clone();
        }
        let file = self.inner.image_file(account, url);
        if file.exists() {
            let file: Arc<Path> = file.into();
            state.images.known.insert(id, Some(file.clone()));
            return Some(file);
        }
        state.images.known.insert(id.clone(), None);
        if is_github(url) {
            state.images.queue.push_back(id);
            drop(state);
            self.inner.wake.notify_all();
        }
        None
    }
}

/// GitHub serves every image in a comment through its own proxy, so other hosts have no
/// business seeing who reads what.
fn is_github(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|u| u.split(['/', '?', '#']).next()).unwrap_or_default();
    ["githubusercontent.com", "github.com", "githubassets.com"]
        .iter()
        .any(|h| host == *h || host.strip_suffix(h).is_some_and(|sub| sub.ends_with('.')))
}

/// Pictures GPUI can decode cheaply. SVG is left out: GPUI loads every system font for it.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF8")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// FNV-1a. Only has to be stable and spread well.
fn name(url: &str) -> String {
    let hash = url.bytes().fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128, |h, b| {
        (h ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
    });
    format!("{hash:032x}")
}

impl Inner {
    fn image_dir(&self, account: u64) -> PathBuf {
        self.config.home.join("images").join(account.to_string())
    }

    fn image_file(&self, account: u64, url: &str) -> PathBuf {
        self.image_dir(account).join(name(url))
    }

    pub(crate) fn forget_images(&self, account: u64) {
        let mut state = self.state();
        state.images.known.retain(|(a, _), _| *a != account);
        state.images.queue.retain(|(a, _)| *a != account);
        drop(state);
        let _ = std::fs::remove_dir_all(self.image_dir(account));
    }

    pub(crate) fn fetch_images(self: &Arc<Self>) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .https_only(true)
            .user_agent("Oxel")
            .build()
            .into();
        loop {
            let job = self.wait(None, |s| if s.stop { Some(None) } else { s.images.queue.pop_front().map(Some) });
            let Some(Some((account, url))) = job else { return };
            let file = self.image_file(account, &url);
            let saved = agent
                .get(&url)
                .call()
                .and_then(|mut r| r.body_mut().with_config().limit(MAX_BYTES).read_to_vec())
                .ok()
                .filter(|bytes| is_picture(bytes))
                .and_then(|bytes| save(&file, &bytes).ok());
            let mut state = self.state();
            if saved.is_some() {
                state.images.known.insert((account, url.clone()), Some(file.into()));
                drop(state);
                self.store.announce(Change::Image(url));
            }
        }
    }
}

/// Writes next to the real name first, so a half-written file is never shown.
fn save(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = file.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(part, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_is_asked_for_images() {
        assert!(is_github("https://avatars.githubusercontent.com/u/1?v=4"));
        assert!(is_github("https://github.com/user-attachments/assets/1"));
        for bad in [
            "https://evilgithub.com/x",
            "http://github.com/x",
            "https://github.com.evil.io/x",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!is_github(bad), "{bad}");
        }
    }
}
