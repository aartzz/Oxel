//! Changing wikis. Every change is a commit on top of the newest one, and says what it was made
//! from: so it can be sent twice, and never replaces what somebody else wrote meanwhile.

use git::{Author, GitError, Wiki};
use github::ApiError;
use serde::{Deserialize, Serialize};

use super::{LONGEST, find, history, index, links, page, title};
use crate::{Inner, Want};

/// So often somebody else may be faster before Oxel gives up.
const TRIES: usize = 5;
/// GitHub takes no larger pictures in comments either.
pub const LARGEST_PICTURE: usize = 10 << 20;

/// A change of a wiki. `base` is the content it was made from, as in [`super::Text::blob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WikiChange {
    /// Writes a page. `was` is where it is now, and `None` for a new one.
    Save {
        path: String,
        was: Option<Old>,
        text: String,
        message: String,
        /// Pictures that the text shows, from [`crate::Engine::keep_wiki_picture`].
        #[serde(default)]
        pictures: Vec<Picture>,
    },
    Delete {
        page: Old,
        message: String,
    },
    /// Takes back what changed between two commits, in one file or in all. Since the one before if
    /// `from` is `None`.
    Revert {
        from: Option<String>,
        to: String,
        path: Option<String>,
        message: String,
    },
}

/// A file as somebody saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Old {
    pub path: String,
    pub base: String,
}

/// A picture that is in the clone, but in no commit yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub path: String,
    pub blob: String,
}

type Files = Vec<(String, Option<Vec<u8>>)>;

fn no(words: impl Into<String>) -> GitError {
    GitError::InvalidInput(words.into())
}

/// Two names that github.com, or a Mac with a clone, can't tell apart.
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl WikiChange {
    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        let mut wants = vec![index(repo), history(repo, None)];
        let mut add = |path: &str| wants.extend([page(repo, path, None), history(repo, Some(path))]);
        match self {
            // An old name is gone after this, so there is nothing to ask for.
            Self::Save { path, .. } => add(path),
            Self::Delete { .. } => {}
            Self::Revert { path, .. } => path.iter().for_each(|path| add(path)),
        }
        wants
    }

    fn message(&self) -> &str {
        match self {
            Self::Save { message, .. } | Self::Delete { message, .. } | Self::Revert { message, .. } => message,
        }
    }

    /// What has to change on top of `head`. Nothing if it's all there already.
    fn files(&self, wiki: &Wiki, head: &str) -> git::Result<Files> {
        match self {
            Self::Save { path, was, text, pictures, .. } => save(wiki, head, path, was.as_ref(), text, pictures),
            Self::Delete { page, .. } => match wiki.blob_of(head, &page.path)? {
                None => Ok(vec![]),
                Some(now) if now == page.base => Ok(vec![(page.path.clone(), None)]),
                Some(_) => Err(changed(&page.path)),
            },
            Self::Revert { from, to, path, .. } => {
                let from = match from {
                    Some(from) => from.clone(),
                    None => wiki
                        .log(to, path.as_deref(), 2)?
                        .into_iter()
                        .nth(1)
                        .map(|c| c.oid)
                        .ok_or_else(|| no("nothing came before this"))?,
                };
                revert(wiki, head, &from, to, path.as_deref())
            }
        }
    }
}

fn changed(path: &str) -> GitError {
    no(format!("somebody changed “{}” meanwhile", title(path)))
}

fn save(
    wiki: &Wiki,
    head: &str,
    path: &str,
    was: Option<&Old>,
    text: &str,
    pictures: &[Picture],
) -> git::Result<Files> {
    let there = wiki.files(head)?;
    let at = |path: &str| there.iter().find(|f| f.path == path).map(|f| f.blob.as_str());
    let mut text = text.replace("\r\n", "\n");
    if let Some(old) = was {
        let before = wiki.read(&old.base)?;
        let before = Some(&before).filter(|b| b.len() <= LONGEST).and_then(|b| std::str::from_utf8(b).ok());
        let before =
            before.ok_or_else(|| no("this page is too long, or not written in UTF-8, so Oxel would damage it"))?;
        // Otherwise every line would count as changed.
        if before.contains("\r\n") {
            text = text.replace('\n', "\r\n");
        }
    }
    let blob = wiki.keep(text.as_bytes())?;
    let moved = was.filter(|old| old.path != path);
    let mut files = vec![];
    if at(path) == Some(&*blob) && moved.is_none_or(|old| at(&old.path).is_none()) {
        // It arrived before, or somebody wrote the same.
    } else {
        if let Some(old) = was {
            match at(&old.path) {
                Some(now) if now == old.base => {}
                Some(_) => return Err(changed(&old.path)),
                None => return Err(no(format!("somebody deleted or renamed “{}” meanwhile", title(&old.path)))),
            }
        }
        let own = was.map(|old| old.path.as_str());
        if own != Some(path) {
            let mut others = there.iter().filter(|f| Some(f.path.as_str()) != own);
            // Pages are found by name, in whatever folder and format they are.
            let taken = others.any(|f| {
                same_name(&f.path, path)
                    || (links::format(&f.path).is_some() && same_name(links::slug(&f.path), links::slug(path)))
            });
            if taken {
                return Err(no(format!("there is a page called “{}” already", title(path))));
            }
        }
        files.extend(moved.map(|old| (old.path.clone(), None)));
        files.push((path.to_string(), Some(text.into_bytes())));
    }
    for picture in pictures {
        match at(&picture.path) {
            Some(now) if now == picture.blob => {}
            Some(_) => return Err(no(format!("there is another file at {}", picture.path))),
            None => {
                let bytes = wiki.read(&picture.blob);
                let bytes = bytes.map_err(|_| no(format!("the picture {} is gone, paste it again", picture.path)))?;
                files.push((picture.path.clone(), Some(bytes)));
            }
        }
    }
    Ok(files)
}

/// Puts the older content back. Where somebody wrote more since, only the lines in question.
fn revert(wiki: &Wiki, head: &str, from: &str, to: &str, path: Option<&str>) -> git::Result<Files> {
    let (old, new, now) = (wiki.files(from)?, wiki.files(to)?, wiki.files(head)?);
    let blob = |files: &[git::WikiFile], path: &str| files.iter().find(|f| f.path == path).map(|f| f.blob.clone());
    let mut paths: Vec<&str> = old.iter().chain(&new).map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    let mut files = vec![];
    for path in paths.into_iter().filter(|p| path.is_none_or(|only| only == *p)) {
        let (before, after, current) = (blob(&old, path), blob(&new, path), blob(&now, path));
        if before == after || current == before {
            continue;
        }
        let content = if current == after {
            before.map(|blob| wiki.read(&blob)).transpose()?
        } else {
            let (Some(before), Some(after), Some(current)) = (before, after, current) else {
                return Err(changed(path));
            };
            let merged = wiki.merge(&current, &after, &before)?.ok_or_else(|| changed(path))?;
            if wiki.keep(&merged)? == current {
                continue;
            }
            Some(merged)
        };
        files.push((path.to_string(), content));
    }
    Ok(files)
}

impl Inner {
    /// Sends a change of a wiki.
    pub(crate) fn write_wiki(&self, account: u64, repo: &str, change: &WikiChange) -> Result<(), ApiError> {
        let accounts = self.store.accounts().map_err(crate::inbox::local)?;
        let login = accounts.into_iter().find(|a| a.id == account).map(|a| a.login).ok_or(ApiError::SignedOut)?;
        // The address that GitHub shows as this person, without giving the real one away.
        let author = Author { email: format!("{account}+{login}@users.noreply.github.com"), name: login };
        self.in_wiki_alone(account, repo, |wiki| {
            for _ in 0..TRIES {
                wiki.fetch()?;
                let head = wiki.head()?.ok_or_else(|| no("the first page has to be written on github.com"))?;
                let files = change.files(wiki, &head)?;
                if files.is_empty() {
                    return Ok(());
                }
                let commit = wiki.commit(&head, &files, change.message(), &author)?;
                match wiki.push(&commit) {
                    // Somebody was faster. The next round looks at what they did.
                    Err(GitError::Rejected(_)) => {}
                    answer => return answer,
                }
            }
            Err(no("others keep changing this wiki, try again in a moment"))
        })
    }

    /// Puts a picture into the clone, where it waits for the page that shows it.
    pub(crate) fn keep_wiki_picture(
        &self,
        account: u64,
        repo: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<Picture, ApiError> {
        let not = |message: &str| ApiError::Status { status: 0, message: message.into() };
        if bytes.len() > LARGEST_PICTURE {
            return Err(not("a picture may have up to 10 MB"));
        }
        if name.ends_with('.') {
            // The clipboard may hold a format that browsers don't show.
            let picture = image::load_from_memory(bytes).map_err(|_| not("Oxel can't read this picture"))?;
            let mut png = std::io::Cursor::new(vec![]);
            picture.write_to(&mut png, image::ImageFormat::Png).map_err(|_| not("Oxel can't read this picture"))?;
            return self.keep_wiki_picture(account, repo, &format!("{name}png"), png.get_ref());
        }
        let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_lowercase()).unwrap_or_default();
        if !["png", "jpg", "jpeg", "gif", "svg", "webp"].contains(&&*ending) {
            return Err(not("wikis show PNG, JPEG, GIF, SVG and WebP pictures"));
        }
        let blob =
            self.in_wiki(account, repo, |wiki| if wiki.exists() { wiki.keep(bytes) } else { Err(no("no wiki yet")) })?;
        // Two pictures never have the same name, and the same one isn't stored twice.
        let stem: String = name[..name.len() - ending.len() - 1]
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .take(60)
            .collect();
        let stem = stem.trim_matches('-');
        let stem = if stem.is_empty() { "image" } else { stem };
        Ok(Picture { path: format!("images/{stem}-{}.{ending}", &blob[..8]), blob })
    }
}

impl crate::Engine {
    /// Keeps a picture for a page that is being written. Its path goes into the text, and the
    /// picture into [`WikiChange::Save`]. Reads and writes files, so not for the main thread.
    pub fn keep_wiki_picture(&self, account: u64, repo: &str, name: &str, bytes: &[u8]) -> Result<Picture, ApiError> {
        self.inner.keep_wiki_picture(account, repo, name, bytes)
    }
}

/// Whether a title is free for a page, as far as this Mac knows.
pub fn is_free(pages: &[String], path: &str) -> bool {
    find(pages, links::slug(path)).is_none()
}

/// The words of a refusal that are about somebody else having written.
pub fn is_conflict(error: &str) -> bool {
    error.contains("meanwhile")
}
