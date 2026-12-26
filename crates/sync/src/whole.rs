//! Whole files of a repository, kept on disk for what needs all of a file: PDF, sound, databases, and anything
//! over the 1 MB that GitHub's `contents` holds.

use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime},
};

use github::ApiError;
use store::Change;

use crate::{Engine, Inner};

/// GitHub's API gives no file that is larger.
pub const LARGEST: u64 = 100 << 20;
/// All files kept for an account. The oldest go first.
const ROOM: u64 = 500 << 20;
/// How often a page hears how far a download is.
const TELL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq)]
pub enum Whole {
    /// How many bytes are here. [`Change::Image`] tells when to ask again.
    Loading(u64),
    Here(Arc<Path>),
    Failed(String),
}

/// A file as the kind of address that players and databases take.
pub fn address(file: &Path) -> String {
    let path = file.to_string_lossy().replace('\\', if cfg!(windows) { "/" } else { "\\" });
    // A letter of a drive keeps its colon.
    format!("file:///{}", crate::code::encode_path(&path).replacen("%3A", ":", usize::from(cfg!(windows))))
}

/// By account, content and name.
pub(crate) type Wholes = HashMap<(u64, String, String), Whole>;

/// The name in a folder of its own, so that other programs see what kind of file it is.
fn file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().map(|c| if c.is_control() || r#":*?"<>|"#.contains(c) { '-' } else { c }).collect();
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { "file".into() } else { name.into() }
}

/// The size and the time of a file, with the folder it is alone in.
type Kept = (SystemTime, u64, PathBuf);

fn kept(folder: &Path) -> Vec<Kept> {
    let folders = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let one = |folder: std::fs::DirEntry| {
        let files = std::fs::read_dir(folder.path()).ok()?.flatten().filter_map(|f| f.metadata().ok());
        let (mut size, mut newest) = (0, SystemTime::UNIX_EPOCH);
        for file in files {
            size += file.len();
            newest = newest.max(file.modified().unwrap_or(newest));
        }
        Some((newest, size, folder.path()))
    };
    folders.filter_map(one).collect()
}

/// Removes the oldest until `more` fits.
fn make_room(folder: &Path, more: u64, room: u64) {
    let mut kept = kept(folder);
    kept.sort();
    let mut size: u64 = kept.iter().map(|(_, size, _)| size).sum::<u64>() + more;
    for (_, its, path) in kept {
        if size <= room {
            return;
        }
        if std::fs::remove_dir_all(path).is_ok() {
            size -= its;
        }
    }
}

impl Engine {
    /// The file with the content `sha`, as a file on disk. Downloads it if it isn't there yet.
    pub fn whole_file(&self, account: u64, repo: &str, path: &str, sha: &str, size: u64) -> Whole {
        if size > LARGEST {
            return Whole::Failed("GitHub gives other apps no files over 100 MB".into());
        }
        if !crate::code::is_full_sha(sha) {
            return Whole::Failed("GitHub didn't say which content it has".into());
        }
        let id = (account, sha.to_string(), file_name(path));
        let to = self.inner.whole_dir(account).join(sha).join(&id.2);
        let mut state = self.inner.state();
        match state.wholes.get(&id) {
            // The system or the user may have cleared the folder.
            Some(Whole::Here(file)) if !file.exists() => {}
            Some(known) => return known.clone(),
            None if to.exists() => {
                let here = Whole::Here(to.into());
                state.wholes.insert(id, here.clone());
                return here;
            }
            None => {}
        }
        state.wholes.insert(id.clone(), Whole::Loading(0));
        drop(state);
        let (inner, from) = (self.inner.clone(), format!("/repos/{repo}/git/blobs/{sha}"));
        thread::spawn(move || {
            let done = match inner.load_whole(&id, &from, &to, size) {
                Ok(()) => Whole::Here(to.into()),
                Err(ApiError::Canceled) => return,
                Err(e) => Whole::Failed(e.to_string()),
            };
            inner.set_whole(id, done);
        });
        Whole::Loading(0)
    }

    /// Asks again for one that failed.
    pub fn whole_file_again(&self, account: u64, path: &str, sha: &str) {
        self.inner.state().wholes.remove(&(account, sha.to_string(), file_name(path)));
        self.inner.store.announce(Change::Image(String::new()));
    }
}

impl Inner {
    /// Next to the pictures, so it goes when they do.
    fn whole_dir(&self, account: u64) -> PathBuf {
        self.config.home.join("images").join(account.to_string()).join("files")
    }

    /// Whether this address is that of a file we loaded.
    pub(crate) fn is_whole(&self, url: &str) -> bool {
        url.starts_with(&address(&self.config.home.join("images"))) && !url.contains("..")
    }

    fn set_whole(&self, id: (u64, String, String), whole: Whole) {
        let mut state = self.state();
        // Signed out meanwhile.
        if !state.wholes.contains_key(&id) {
            return;
        }
        state.wholes.insert(id, whole);
        drop(state);
        self.store.announce(Change::Image(String::new()));
    }

    fn load_whole(&self, id: &(u64, String, String), from: &str, to: &Path, size: u64) -> Result<(), ApiError> {
        let client = self.client(id.0).ok_or(ApiError::SignedOut)?;
        make_room(&self.whole_dir(id.0), size, ROOM);
        let folder = to.parent().unwrap_or(to);
        std::fs::create_dir_all(folder).map_err(ApiError::Disk)?;
        let mut file = tempfile::NamedTempFile::new_in(folder).map_err(ApiError::Disk)?;
        let told = std::cell::Cell::new(Instant::now());
        client.download_file(from, &mut file, &|got| {
            if self.state().stop || got > LARGEST {
                return false;
            }
            if told.get().elapsed() >= TELL {
                told.set(Instant::now());
                self.set_whole(id.clone(), Whole::Loading(got));
            }
            true
        })?;
        file.flush().map_err(ApiError::Disk)?;
        file.persist(to).map_err(|e| ApiError::Disk(e.error))?;
        Ok(())
    }

    pub(crate) fn forget_wholes(&self, account: u64) {
        self.state().wholes.retain(|(a, ..), _| *a != account);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_their_folder() {
        assert_eq!(file_name("docs/a.pdf"), "a.pdf");
        assert_eq!(file_name("docs/.."), "file");
        assert_eq!(file_name("a/b\\..\\c:d"), "c-d");
        assert_eq!(file_name(".env"), "env");
    }

    #[cfg(unix)]
    #[test]
    fn an_address_holds_any_name() {
        assert_eq!(address(Path::new("/a b/50%?#.mp4")), "file:///a%20b/50%25%3F%23.mp4");
    }

    #[test]
    fn the_oldest_files_make_room() {
        let dir = tempfile::tempdir().unwrap();
        for (name, age) in [("old", 300), ("new", 100), ("middle", 200)] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            let file = std::fs::File::create(dir.path().join(name).join("a")).unwrap();
            file.set_len(10).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        }
        let left = || {
            let mut names: Vec<_> =
                kept(dir.path()).into_iter().map(|(.., p)| p.file_name().unwrap().to_owned()).collect();
            names.sort();
            names
        };
        make_room(dir.path(), 5, 40);
        assert_eq!(left().len(), 3);
        make_room(dir.path(), 5, 30);
        assert_eq!(left(), ["middle", "new"]);
        make_room(dir.path(), 25, 30);
        assert!(left().is_empty());
    }
}
