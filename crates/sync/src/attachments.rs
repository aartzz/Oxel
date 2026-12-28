//! Pictures and videos in what the user writes. GitHub has no API for them, but `gh` may upload them.
//!
//! The text itself says which files belong to it: `![alt](oxel-attachment:<folder>/<name>)`. So a
//! draft or a waiting change that keeps the text keeps the files as well, and a file goes away once
//! no text names it.

use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use ::gh::ATTACH;
use github::{
    ApiError, Client,
    models::{Comment, Issue},
};
use image::{GenericImageView, ImageFormat, imageops::FilterType};
use store::Store;

use crate::{
    Engine, GhInfo, Inner,
    action::{Action, Created, Edit, Remark, parse_iso_unix},
    gh::refusal,
};

/// Stands before the folder and the name of a file that is still on this Mac.
pub const SCHEME: &str = "oxel-attachment:";

/// What GitHub takes, and how much of it. The numbers are those of `gh`.
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];
const VIDEOS: [&str; 3] = ["mp4", "mov", "webm"];
const PICTURE_BYTES: u64 = 10 << 20;
const VIDEO_BYTES: u64 = 100 << 20;
pub const MOST_FILES: usize = 50;

/// Between the name and the extension of a picture at half its size.
const HALF: &str = "-half";

/// A file that a text names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub folder: String,
    pub name: String,
    pub alt: String,
    /// The whole `![alt](address)` in the text.
    pub at: Range<usize>,
    /// Only the address in it.
    pub address: Range<usize>,
}

impl Attachment {
    pub fn is_video(&self) -> bool {
        VIDEOS.contains(&extension(&self.name).as_str())
    }

    pub fn url(&self) -> String {
        url(&self.folder, &self.name)
    }

    /// Whether the text has the small version.
    pub fn is_half(&self) -> bool {
        self.name.rsplit_once('.').is_some_and(|(stem, _)| stem.ends_with(HALF))
    }
}

fn url(folder: &str, name: &str) -> String {
    format!("{SCHEME}{folder}/{name}")
}

/// How a file stands in a text.
pub fn reference(alt: &str, url: &str) -> String {
    let mut escaped = String::with_capacity(alt.len());
    for c in alt.chars() {
        match c {
            '\\' | '[' | ']' => escaped.extend(['\\', c]),
            '\n' | '\r' => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    format!("![{escaped}]({url})")
}

/// The files that a text names, in order.
pub fn attachments(text: &str) -> Vec<Attachment> {
    let mut found: Vec<Attachment> = vec![];
    let opening = format!("]({SCHEME}");
    for (bracket, _) in text.match_indices(&opening) {
        let start = bracket + 2;
        let Some(length) = text[start..].find(')') else { continue };
        let Some((folder, name)) = split(&text[start..start + length]) else { continue };
        // Back to where the text of this one starts. Brackets in it come in pairs or are escaped.
        let from = found.last().map_or(0, |last| last.at.end);
        let escaped = |at: usize| text[from..at].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
        let mut open = 1;
        let first = text[from..bracket].rmatch_indices(['[', ']']).map(|(i, c)| (from + i, c)).find(|(at, c)| {
            if !escaped(*at) {
                open += if *c == "]" { 1 } else { -1 };
            }
            open == 0
        });
        let Some((first, _)) = first else { continue };
        let at = if text[from..first].ends_with('!') { first - 1 } else { first };
        let mut alt = String::new();
        let mut chars = text[first + 1..bracket].chars();
        while let Some(c) = chars.next() {
            alt.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
        }
        found.push(Attachment {
            folder: folder.into(),
            name: name.into(),
            alt,
            at: at..start + length + 1,
            address: start..start + length,
        });
    }
    found
}

/// Folder and name in an address. Nothing that could lead out of the folder gets through.
fn split(url: &str) -> Option<(&str, &str)> {
    let (folder, name) = url.strip_prefix(SCHEME)?.split_once('/')?;
    let fine = folder.len() == 16
        && folder.bytes().all(|b| b.is_ascii_hexdigit())
        && !name.starts_with(['.', '-'])
        && name.len() <= 120
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    fine.then_some((folder, name))
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Whether GitHub would take a file, going by its name and size.
fn check(name: &str, bytes: u64) -> Result<(), String> {
    let kind = extension(name);
    let (what, most) = if PICTURES.contains(&kind.as_str()) {
        ("Pictures", PICTURE_BYTES)
    } else if VIDEOS.contains(&kind.as_str()) {
        ("Videos", VIDEO_BYTES)
    } else {
        return Err(format!("GitHub doesn't take {name} here. It takes PNG, JPEG, GIF, WebP, SVG, MP4, MOV and WebM."));
    };
    match bytes {
        0 => Err(format!("{name} is empty.")),
        n if n > most => Err(format!("{name} is too big. {what} can have up to {} MB.", most >> 20)),
        _ => Ok(()),
    }
}

/// A name that needs no escaping anywhere.
fn clean(name: &str) -> String {
    let (stem, kind) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut plain = String::new();
    for c in stem.chars().take(80) {
        match c {
            c if c.is_ascii_alphanumeric() || "._".contains(c) => plain.push(c),
            _ if plain.ends_with('-') => {}
            _ => plain.push('-'),
        }
    }
    let plain = plain.trim_matches(['-', '.']);
    let plain = if plain.is_empty() { "image" } else { plain };
    // Only the button makes these.
    let plain = plain.strip_suffix(HALF).unwrap_or(plain);
    format!("{plain}.{}", kind.to_ascii_lowercase())
}

/// Files that a text field may still need, though nothing saved names them yet: the text can be
/// younger than its draft, and undo can bring a file back.
pub struct Shelf {
    folder: String,
    held: Mutex<HashSet<String>>,
    inner: Arc<Inner>,
}

impl Shelf {
    /// Keeps the files that are in this text, too.
    pub fn hold(&self, text: &str) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        for file in attachments(text) {
            if held.insert(file.folder.clone()) {
                self.inner.state().held.push(file.folder);
            }
        }
    }

    fn dir(&self) -> PathBuf {
        self.inner.attachments_dir().join(&self.folder)
    }

    /// Copies a file here and returns its address, or says why GitHub wouldn't take it.
    pub fn add_file(&self, file: &Path) -> Result<String, String> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let about = file.metadata().map_err(|e| format!("Could not read {name}: {e}"))?;
        if about.is_dir() {
            return Err(format!("{name} is a folder."));
        }
        check(&name, about.len())?;
        self.put(&name, |to| std::fs::copy(file, to).map(drop))
    }

    /// Keeps a picture that has no file, such as a screenshot in the clipboard.
    pub fn add_picture(&self, kind: &str, bytes: &[u8]) -> Result<String, String> {
        if PICTURES.contains(&kind) {
            let name = format!("image.{kind}");
            check(&name, bytes.len() as u64)?;
            return self.put(&name, |to| std::fs::write(to, bytes));
        }
        if bytes.len() > 50 << 20 {
            return Err("This picture is too large.".into());
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| "Oxel can't read this picture.".to_string())?;
        let mut limits = image::Limits::default();
        (limits.max_image_width, limits.max_image_height) = (Some(12_000), Some(12_000));
        limits.max_alloc = Some(256 << 20);
        reader.limits(limits);
        let picture = reader.decode().map_err(|_| "Oxel can't read this picture.".to_string())?;
        let mut png = std::io::Cursor::new(vec![]);
        picture.write_to(&mut png, ImageFormat::Png).map_err(|e| format!("Could not save this picture: {e}"))?;
        self.add_picture("png", png.get_ref())
    }

    fn put(&self, name: &str, write: impl FnOnce(&Path) -> std::io::Result<()>) -> Result<String, String> {
        let dir = self.dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not keep {name}: {e}"))?;
        let name = clean(name);
        let (stem, kind) = name.rsplit_once('.').unwrap_or((&name, ""));
        let mut names = (1..).map(|n| if n == 1 { name.clone() } else { format!("{stem}-{n}.{kind}") });
        let free = names.find(|n| !dir.join(n).exists()).unwrap_or_default();
        write(&dir.join(&free)).map_err(|e| format!("Could not keep {free}: {e}"))?;
        Ok(url(&self.folder, &free))
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        let held = self.held.get_mut().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.inner.state();
        for folder in held.iter() {
            if let Some(at) = state.held.iter().position(|h| h == folder) {
                state.held.swap_remove(at);
            }
        }
    }
}

/// What the row below a text field says about a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFacts {
    pub bytes: u64,
    /// Width and height of a picture, in pixels.
    pub size: Option<(u32, u32)>,
    pub can_be_half: bool,
}

/// Whether files can be added, as far as `gh` goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanAttach {
    Yes,
    /// Oxel is still looking for `gh`.
    Looking,
    /// Why not, and what would help.
    No(String),
}

impl Engine {
    /// Room for the files of one text.
    pub fn shelf(&self) -> Shelf {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros() as u64;
        // Two in the same microsecond get different ones.
        let last = LAST.fetch_max(now, Ordering::Relaxed);
        let id = if last >= now { LAST.fetch_add(1, Ordering::Relaxed) + 1 } else { now };
        let folder = format!("{id:016x}");
        self.inner.state().held.push(folder.clone());
        Shelf { held: Mutex::new([folder.clone()].into()), folder, inner: self.inner.clone() }
    }

    pub fn can_attach(&self, account: u64) -> CanAttach {
        match self.gh() {
            GhInfo::Off => {
                CanAttach::No("Files are uploaded by GitHub's gh command, which is off in the settings".into())
            }
            GhInfo::Looking => CanAttach::Looking,
            GhInfo::Trouble(why) => CanAttach::No(why),
            GhInfo::Found { .. } => match self.gh_for(account) {
                None | Some(Ok(())) => match self.inner.desk.find().and_then(|gh| gh.at_least(ATTACH)) {
                    Ok(()) => CanAttach::Yes,
                    Err(e) => CanAttach::No(e.to_string()),
                },
                Some(Err(why)) => CanAttach::No(why),
            },
        }
    }

    /// Where a file from a text is, if it's still there.
    pub fn attached_file(&self, url: &str) -> Option<PathBuf> {
        self.inner.attached_file(url)
    }

    pub fn file_facts(&self, file: &Attachment) -> Option<FileFacts> {
        let path = self.attached_file(&file.url())?;
        let bytes = path.metadata().ok()?.len();
        let size = (!file.is_video()).then(|| image::image_dimensions(&path).ok()).flatten();
        let can_be_half = size.is_some() && ["png", "jpg", "jpeg"].contains(&extension(&file.name).as_str());
        Some(FileFacts { bytes, size, can_be_half })
    }

    /// The address of the same picture at half its size, or of the full one if it's small already.
    /// Screenshots of a Retina display have four pixels for each point.
    pub fn halve(&self, file: &Attachment) -> Result<String, String> {
        let failed = |e: &dyn std::fmt::Display| format!("Could not change the size of {}: {e}", file.name);
        let path = self.attached_file(&file.url()).ok_or_else(|| failed(&"it's gone"))?;
        let (stem, kind) = file.name.rsplit_once('.').ok_or_else(|| failed(&"it has no type"))?;
        if let Some(full) = stem.strip_suffix(HALF) {
            return Ok(url(&file.folder, &format!("{full}.{kind}")));
        }
        let name = format!("{stem}{HALF}.{kind}");
        let small = path.with_file_name(&name);
        if !small.exists() {
            let picture = image::open(&path).map_err(|e| failed(&e))?;
            let (width, height) = picture.dimensions();
            let half = picture.resize_exact((width / 2).max(1), (height / 2).max(1), FilterType::Lanczos3);
            half.save(&small).map_err(|e| failed(&e))?;
        }
        Ok(url(&file.folder, &name))
    }
}

impl Inner {
    pub(crate) fn attachments_dir(&self) -> PathBuf {
        self.config.home.join("attachments")
    }

    pub(crate) fn attached_file(&self, url: &str) -> Option<PathBuf> {
        let (folder, name) = split(url)?;
        Some(self.attachments_dir().join(folder).join(name)).filter(|path| path.is_file())
    }

    /// Removes files that no draft, no waiting change and no open text field names.
    pub(crate) fn sweep_attachments(&self) {
        let Ok(folders) = std::fs::read_dir(self.attachments_dir()) else { return };
        for folder in folders.flatten() {
            let name = folder.file_name().to_string_lossy().into_owned();
            let held = || self.state().held.contains(&name);
            // Asked last, so that a text can't be saved between the two.
            let unused =
                |store: &Store| !held() && !store.mentions(&format!("{SCHEME}{name}/")).unwrap_or(true) && !held();
            if name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit()) && unused(&self.store) {
                let _ = std::fs::remove_dir_all(folder.path());
            }
        }
    }

    /// Sends a change that has files. `gh` uploads them and puts their addresses into the text.
    pub(crate) fn send_with_files(
        &self,
        account: u64,
        action: &Action,
        files: &[Attachment],
    ) -> Result<Option<Created>, ApiError> {
        let Some((what, body)) = Self::command(&self.store, account, action) else {
            return Err(ApiError::Gh(
                "GitHub's gh command can only add files to new comments, and to issues and pull requests themselves. \
                 Take the files out to send this"
                    .into(),
            ));
        };
        if files.len() > MOST_FILES {
            return Err(ApiError::Gh(format!("GitHub takes up to {MOST_FILES} files at once")));
        }
        if let Action::Edit { repo, number, edit: Edit::ChangeComment { before: Some(before), .. } } = action {
            let client = self.client(account).ok_or(ApiError::SignedOut)?;
            crate::comment_tools::may_replace(&client, &format!("/repos/{repo}/issues/{number}"), before, body)?;
        }
        let login = self.desk.login(account).ok_or(ApiError::SignedOut)?;
        let mut args = what;
        let mut named = HashSet::new();
        for file in files.iter().filter(|f| named.insert(f.url())) {
            if self.attached_file(&file.url()).is_none() {
                return Err(ApiError::Gh(format!("{} is no longer there. Add it again", file.name)));
            }
            args.push(format!("--attach=./{}/{}", file.folder, file.name));
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let go_on = || !self.state().stop;
        let said = self
            .desk
            .find()
            .and_then(|gh| gh.upload(&self.attachments_dir(), &args, &outgoing(body), &login, &go_on))
            .map_err(refusal)?;
        let text = said.text();
        let address = text.lines().rev().map(str::trim).find(|line| line.starts_with("http"));
        match (said.worked(), address) {
            (true, address) => match action {
                Action::CreateIssue { repo, .. } | Action::CreatePull { repo, .. } => {
                    let number = address.and_then(|a| a.rsplit('/').next()?.parse().ok());
                    let is_pr = matches!(action, Action::CreatePull { .. });
                    // It worked, but not knowing which one it is counts as not knowing.
                    let number = number.ok_or_else(|| refusal(::gh::GhError::Offline { arrived: true }))?;
                    Ok(Some(Created { number, repo: repo.clone(), is_pr }))
                }
                _ => Ok(None),
            },
            // It goes on without a file that failed, if another one worked.
            (false, Some(_)) => Err(ApiError::Gh(format!(
                "this is on GitHub now, but not with all of its files: {}. Discard it here, and add the rest there",
                complaint(&said.stderr)
            ))),
            (false, None) => Err(match said.why() {
                ::gh::GhError::Failed(_) => ApiError::Gh(format!("gh said: {}", complaint(&said.stderr))),
                why => refusal(why),
            }),
        }
    }

    /// The command for a change, without its files, and the text it gets. `None` if there is none.
    fn command<'a>(store: &Store, account: u64, action: &'a Action) -> Option<(Vec<String>, &'a str)> {
        let command = |of: &str, what: &str, rest: &[&str]| {
            let start = [of, what].into_iter().chain(rest.iter().copied());
            start.chain(["--body-file=-"]).map(String::from).collect::<Vec<_>>()
        };
        Some(match action {
            Action::Edit { repo, number, edit } => {
                let of = if is_pull(store, account, repo, *number) { "pr" } else { "issue" };
                let (what, body) = match edit {
                    Edit::Comment { body } => ("comment", body),
                    Edit::ChangeComment { on: Remark::Description, body, .. } => ("edit", body),
                    _ => return None,
                };
                (command(of, what, &[&number.to_string(), &format!("--repo={repo}")]), body)
            }
            Action::CreateIssue { repo, title, body, .. } => {
                (command("issue", "create", &[&format!("--repo={repo}"), &format!("--title={title}")]), body)
            }
            Action::CreatePull { repo, head, base, title, body, draft, .. } => {
                let (repo, title) = (format!("--repo={repo}"), format!("--title={title}"));
                let (head, base) = (format!("--head={head}"), format!("--base={base}"));
                let draft = if *draft { "--draft=true" } else { "--draft=false" };
                (command("pr", "create", &[&repo, &title, &head, &base, draft]), body)
            }
            _ => return None,
        })
    }

    /// Whether a change with files is on GitHub, though nobody said so. The new issue or pull
    /// request comes with it, if it was one.
    pub(crate) fn arrived(
        &self,
        client: &Client,
        account: u64,
        action: &Action,
        since: u64,
    ) -> Option<Option<Created>> {
        let Action::Edit { repo, number, edit } = action else {
            return self.recover_created(client, account, action, since).map(Some);
        };
        match edit {
            Edit::Comment { body } => {
                let login = self.desk.login(account)?;
                let path = format!("/repos/{repo}/issues/comments?sort=created&direction=desc&per_page=50");
                let comments: Vec<Comment> = client.get(&path).ok()?;
                let here = format!("/{number}");
                comments.into_iter().any(|c| {
                    c.html_url.split('#').next().is_some_and(|page| page.ends_with(&here))
                        && c.user.as_ref().is_some_and(|u| u.login.eq_ignore_ascii_case(&login))
                        && parse_iso_unix(&c.created_at).is_some_and(|at| at >= since)
                        && same_text(body, c.body.as_deref().unwrap_or_default())
                })
            }
            Edit::ChangeComment { on: Remark::Description, body, .. } => {
                let issue: Issue = client.get(&format!("/repos/{repo}/issues/{number}")).ok()?;
                same_text(body, issue.body.as_deref().unwrap_or_default())
            }
            _ => false,
        }
        .then_some(None)
    }
}

fn is_pull(store: &Store, account: u64, repo: &str, number: u64) -> bool {
    let saved = |key: String| store.page(account, &key).ok().flatten();
    saved(crate::wants::pull(repo, number).key()).is_some()
}

/// The text with the files where `gh` finds them: below the folder that it runs in.
fn outgoing(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for file in attachments(text) {
        out.push_str(&text[from..file.address.start]);
        out.push_str("./");
        out.push_str(&text[file.address.start + SCHEME.len()..file.address.end]);
        from = file.address.end;
    }
    out + &text[from..]
}

/// Whether `there` is `ours` after its files went up. Their new addresses aren't known.
fn same_text(ours: &str, there: &str) -> bool {
    let plain = |text: &str| text.replace("\r\n", "\n").trim().to_string();
    let (ours, there) = (plain(ours), plain(there));
    let files = attachments(&ours);
    let ends = files.iter().map(|f| f.at.end);
    let starts = files.iter().map(|f| f.at.start).chain([ours.len()]);
    let mut pieces = std::iter::once(0).chain(ends).zip(starts).map(|(from, to)| &ours[from..to]);
    let Some(mut rest) = pieces.next().and_then(|first| there.strip_prefix(first)) else { return false };
    let mut pieces: Vec<&str> = pieces.collect();
    let Some(last) = pieces.pop() else { return rest.is_empty() };
    for piece in pieces {
        // Something stands where the file was.
        let Some(at) = rest.char_indices().nth(1).and_then(|(one, _)| Some(one + rest[one..].find(piece)?)) else {
            return false;
        };
        rest = &rest[at + piece.len()..];
    }
    rest.len() > last.len() && rest.ends_with(last)
}

/// What `gh` complained about, without the folder that means nothing to the user.
fn complaint(said: &str) -> String {
    let line = said.trim().lines().next().unwrap_or("nothing about why it failed");
    let mut words = line.split(' ').map(|word| match word.strip_prefix("./").and_then(|w| w.split_once('/')) {
        Some((folder, name)) if folder.len() == 16 => name,
        _ => word,
    });
    let first = words.next().unwrap_or_default().to_string();
    words.fold(first, |line, word| line + " " + word)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "0123456789abcdef";

    #[test]
    fn finds_the_files_in_a_text() {
        let text = format!(
            "See ![a \\[b\\] c](oxel-attachment:{HOME}/shot.png) and [x] ![](oxel-attachment:{HOME}/clip.mp4)\n\
             ![no](https://x/y.png) ![up](oxel-attachment:{HOME}/../../secret) ![d [e] f](oxel-attachment:{HOME}/z.png)"
        );
        let files = attachments(&text);
        let short: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.alt.as_str())).collect();
        assert_eq!(short, [("shot.png", "a [b] c"), ("clip.mp4", ""), ("z.png", "d [e] f")]);
        assert_eq!(&text[files[0].at.clone()], format!("![a \\[b\\] c](oxel-attachment:{HOME}/shot.png)"));
        assert_eq!(&text[files[1].at.clone()], format!("![](oxel-attachment:{HOME}/clip.mp4)"));
        assert_eq!(reference("a [b]\n\\c", "u"), "![a \\[b\\] \\\\c](u)");
        assert_eq!(attachments(&reference("a [b] \\c", &url(HOME, "x.png")))[0].alt, "a [b] \\c");
        assert!(outgoing(&text).contains(&format!("![](./{HOME}/clip.mp4)")));
        assert!(attachments("](oxel-attachment:0123456789abcdef/x.png)").is_empty());
    }

    #[test]
    fn names_need_no_escaping() {
        assert_eq!(clean("Bildschirmfoto 2026-12-23 um 10.12.01.PNG"), "Bildschirmfoto-2026-12-23-um-10.12.01.png");
        assert_eq!(clean("a#b (1)/../$x.gif"), "a-b-1-..-x.gif");
        assert_eq!(
            (clean("….png"), clean("-rf.png"), clean("x-half.png")),
            ("image.png".into(), "rf.png".into(), "x.png".into())
        );
        assert!(split(&url(HOME, &clean("..png"))).is_some());
    }

    #[test]
    fn says_what_github_would_refuse() {
        assert!(check("a.PNG", 10 << 20).is_ok() && check("a.mov", 100 << 20).is_ok());
        assert!(check("a.png", (10 << 20) + 1).unwrap_err().contains("10 MB"));
        assert!(check("a.webm", (100 << 20) + 1).unwrap_err().contains("100 MB"));
        assert!(check("a.heic", 1).unwrap_err().contains("JPEG"));
        assert!(check("a.png", 0).unwrap_err().contains("empty"));
    }

    #[test]
    fn recognizes_a_text_after_its_files_went_up() {
        let ours = format!("Look\n\n![a](oxel-attachment:{HOME}/a.png)\n\nand\n\n![b](oxel-attachment:{HOME}/b.mov)");
        let there = "Look\r\n\r\n![a](https://github.com/user-attachments/assets/1)\r\n\r\nand\r\n\r\n\
                     https://github.com/user-attachments/assets/2\r\n";
        assert!(same_text(&ours, there));
        assert!(!same_text(&ours, "Look\n\n![a](https://github.com/user-attachments/assets/1)"));
        assert!(!same_text(&ours, &there.replace("and", "or")));
        assert!(same_text("plain", "plain") && !same_text("plain", "plain text"));
        assert_eq!(
            complaint(&format!("could not upload ./{HOME}/a.png: attaching files requires write access\nno comment")),
            "could not upload a.png: attaching files requires write access"
        );
    }
}
