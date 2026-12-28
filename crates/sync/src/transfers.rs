//! Files of releases on their way to GitHub and to this Mac: one after another each way, whatever
//! page is open. Uploads go on after a restart.

use std::{
    fs::File,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use github::actions::Artifact;
use github::{
    ApiError, Client, Method,
    code::{Release, ReleaseAsset},
    http::Upload,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use store::Change;

use crate::{
    Action, Created, Engine, Inner,
    code::{self, encode_path},
    releases::{self, NewFile, ReleaseChange},
};

/// GitHub takes files below this.
pub const TOO_BIG: u64 = 2 << 30;
const ONLY_SMALLER: &str = "GitHub only takes files under 2 GB";
const SAVED: &str = "uploads";
/// How often a page hears about progress.
const TELL: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    Up {
        /// The release's number.
        release: u64,
        file: PathBuf,
        label: Option<String>,
        /// Takes the place of a file with the same name.
        replace: bool,
        /// What to do once all files of this release are up.
        then: Option<ReleaseChange>,
    },
    Down {
        /// Where GitHub has it.
        path: String,
        /// The checksum GitHub knows, such as `sha256:…`.
        digest: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Stage {
    #[default]
    Waiting,
    Running,
    Failed {
        why: String,
        /// Because the release has a file with this name.
        taken: bool,
    },
    /// For a download, where it is, and whether GitHub knew the checksum.
    Done {
        at: Option<PathBuf>,
        checked: bool,
    },
}

/// Where a file came from, as far as `gh` can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Asking,
    /// Built by this workflow, from this commit.
    Known {
        workflow: String,
        commit: String,
    },
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    pub id: u64,
    pub account: u64,
    pub repo: String,
    pub tag: String,
    pub name: String,
    /// 0 if nobody knows, as for the archives of a tag.
    pub size: u64,
    pub done: u64,
    pub way: Direction,
    pub stage: Stage,
    #[serde(skip)]
    pub origin: Option<Origin>,
}

impl Transfer {
    pub fn is_upload(&self) -> bool {
        matches!(self.way, Direction::Up { .. })
    }

    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Waiting | Stage::Running)
    }

    fn is_done(&self) -> bool {
        matches!(self.stage, Stage::Done { .. })
    }

    /// Whether this is a file for that release.
    fn is_for(&self, account: u64, release: u64) -> bool {
        self.account == account && matches!(self.way, Direction::Up { release: r, .. } if r == release)
    }
}

#[derive(Default)]
pub(crate) struct Transfers {
    list: Vec<Transfer>,
    last: u64,
}

impl Transfers {
    fn add(&mut self, transfer: Transfer) -> u64 {
        if self.list.len() >= 200
            && let Some(old) = self.list.iter().position(Transfer::is_done)
        {
            self.list.remove(old);
        }
        self.last += 1;
        self.list.push(Transfer { id: self.last, ..transfer });
        self.last
    }

    fn get(&mut self, id: u64) -> Option<&mut Transfer> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    /// Whether a file for that release isn't up yet.
    fn misses(&self, account: u64, release: u64) -> bool {
        self.list.iter().any(|t| t.is_for(account, release) && !t.is_done())
    }

    /// What happens to a release once its files are up, for all of them alike.
    fn plan(&mut self, account: u64, release: u64, next: Option<&ReleaseChange>) {
        for transfer in self.list.iter_mut().filter(|t| t.is_for(account, release)) {
            if let Direction::Up { then, .. } = &mut transfer.way {
                *then = next.cloned();
            }
        }
    }

    /// Gives what is planned to the first who asks once no file is missing.
    fn take_plan(&mut self, account: u64, release: u64) -> Option<ReleaseChange> {
        if self.misses(account, release) {
            return None;
        }
        let next = self.list.iter().filter(|t| t.is_for(account, release)).find_map(|t| match &t.way {
            Direction::Up { then, .. } => then.clone(),
            Direction::Down { .. } => None,
        });
        self.plan(account, release, None);
        next
    }

    pub(crate) fn forget(&mut self, account: u64) {
        self.list.retain(|t| t.account != account);
    }
}

/// A file to download, as a page knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub repo: String,
    pub tag: String,
    pub name: String,
    pub size: u64,
    pub path: String,
    pub digest: Option<String>,
}

impl Wanted {
    pub fn file(repo: &str, tag: &str, file: &ReleaseAsset) -> Self {
        Self {
            repo: repo.into(),
            tag: tag.into(),
            name: file.name.clone(),
            size: file.size,
            path: format!("/repos/{repo}/releases/assets/{}", file.id),
            digest: file.digest.clone(),
        }
    }

    /// An artifact of a workflow run, as a zip. No tag has a colon, so `run:` tells it apart.
    pub fn artifact(repo: &str, run: u64, artifact: &Artifact) -> Self {
        Self {
            repo: repo.into(),
            tag: format!("run:{run}"),
            name: format!("{}.zip", artifact.name),
            size: artifact.size_in_bytes,
            path: format!("/repos/{repo}/actions/artifacts/{}/zip", artifact.id),
            digest: None,
        }
    }

    /// The code at a tag, as a zip or a tar.
    pub fn code(repo: &str, tag: &str, zip: bool) -> Self {
        let (kind, end) = if zip { ("zipball", "zip") } else { ("tarball", "tar.gz") };
        let short = repo.rsplit('/').next().unwrap_or(repo);
        Self {
            repo: repo.into(),
            tag: tag.into(),
            name: format!("{short}-{tag}.{end}"),
            size: 0,
            path: format!("/repos/{repo}/{kind}/refs/tags/{}", encode_path(tag)),
            digest: None,
        }
    }

    /// Everything at a branch, tag or commit. `rev` may be empty for the default branch, which `shown` names.
    pub fn zip(repo: &str, rev: &str, shown: &str) -> Self {
        let at = if rev.is_empty() { String::new() } else { format!("/{}", encode_path(rev)) };
        Self {
            repo: repo.into(),
            tag: format!("at:{rev}:"),
            name: format!("{}-{shown}.zip", repo.rsplit('/').next().unwrap_or(repo)),
            size: 0,
            path: format!("/repos/{repo}/zipball{at}"),
            digest: None,
        }
    }

    /// One file of the code, by the id of its content.
    pub fn blob(repo: &str, rev: &str, file: &str, sha: &str, size: u64) -> Self {
        Self {
            repo: repo.into(),
            tag: format!("at:{rev}:{file}"),
            name: file.rsplit('/').next().unwrap_or(file).into(),
            size,
            path: format!("/repos/{repo}/git/blobs/{sha}"),
            digest: None,
        }
    }
}

/// The name GitHub gives an uploaded file: signs it doesn't like become dots.
pub fn name_on_github(name: &str) -> String {
    let keeps = |c: char| c.is_ascii_alphanumeric() || "-_.+@~".contains(c);
    let mut out = String::new();
    for c in name.chars().map(|c| if keeps(c) { c } else { '.' }) {
        if c != '.' || !out.ends_with('.') {
            out.push(c);
        }
    }
    out
}

/// A name that stays inside the folder and isn't hidden, whatever the release calls its file.
fn safe_name(name: &str) -> String {
    let plain: String = name.chars().map(|c| if "/\\:".contains(c) || c.is_control() { '-' } else { c }).collect();
    if cfg!(windows) {
        return windows_name(&plain);
    }
    match plain.trim_start_matches(['.', ' ']) {
        "" => "download".into(),
        name => name.into(),
    }
}

// Windows resolves device names even with an extension, including superscript digits.
fn windows_name(plain: &str) -> String {
    let name = plain.trim_matches(['.', ' ']).replace(['<', '>', '"', '|', '?', '*'], "-");
    if name.is_empty() {
        return "download".into();
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n))
    {
        return format!("_{name}");
    }
    name
}

/// `app.tar.gz`, `app (2).tar.gz`, and so on: nothing in the folder is replaced.
fn finish_download(mut part: tempfile::TempPath, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let end = if name.ends_with(".tar.gz") { name.len() - 7 } else { name.rfind('.').unwrap_or(name.len()) };
    let (stem, ending) = name.split_at(end);
    let names = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{stem} ({n}){ending}")));
    for name in names {
        let at = folder.join(name);
        match part.persist_noclobber(&at) {
            Ok(()) => return Ok(at),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => part = err.path,
            Err(err) => return Err(err.error),
        }
    }
    unreachable!()
}

/// Marks a file as one from the internet, as a browser does. Then macOS checks a program in it
/// before it runs for the first time.
#[cfg(target_os = "macos")]
pub(crate) fn quarantine(file: &Path) -> std::io::Result<()> {
    let value = format!("0081;{:x};Oxel;", store::now());
    let said = std::process::Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", &value])
        .arg(file)
        .stdin(std::process::Stdio::null())
        .output()?;
    if said.status.success() { Ok(()) } else { Err(std::io::Error::other("macOS can't mark it as a download")) }
}

#[cfg(windows)]
pub(crate) fn quarantine(file: &Path) -> std::io::Result<()> {
    let mut stream = file.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::write(stream, b"[ZoneTransfer]\r\nZoneId=3\r\n")
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn quarantine(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Writes a file and its checksum at once.
struct Hashed {
    file: BufWriter<File>,
    hash: Sha256,
}

impl Write for Hashed {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What stays free on the disk after a download.
/// What stays free on the disk after a download.
pub(crate) const SPARE: u64 = 500 << 20;

/// How much room there is where `folder` lies, if the system says so.
#[cfg(unix)]
pub(crate) fn free_space(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut found = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends with a zero, and `found` is only read after the call filled it.
    let found = unsafe { (libc::statvfs(path.as_ptr(), found.as_mut_ptr()) == 0).then(|| found.assume_init()) }?;
    #[allow(clippy::unnecessary_cast)]
    Some((found.f_bavail as u64).saturating_mul(found.f_frsize as u64))
}

#[cfg(windows)]
pub(crate) fn free_space(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<_> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: the path is terminated and available lives through the call. Other outputs are optional.
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(available)
}

/// Why a file of this size doesn't fit.
fn too_large(size: u64, free: Option<u64>) -> Option<ApiError> {
    let free = free.filter(|free| size > 0 && *free < size.saturating_add(SPARE))?;
    let message = format!("the disk is too full: the file has {} MB, and {} MB are free", size >> 20, free >> 20);
    Some(ApiError::Status { status: 0, message })
}

/// Loads a file into `folder`. What breaks off, or isn't what GitHub has, leaves nothing behind.
fn download(
    client: &Client,
    transfer: &Transfer,
    folder: &Path,
    progress: &dyn Fn(u64) -> bool,
) -> Result<Stage, ApiError> {
    let Direction::Down { path, digest } = &transfer.way else { return Err(ApiError::NotFound) };
    std::fs::create_dir_all(folder).map_err(ApiError::Disk)?;
    let free = free_space(folder);
    if let Some(why) = too_large(transfer.size, free) {
        return Err(why);
    }
    if transfer.size == 0
        && let Some(free) = free.filter(|free| *free < SPARE)
    {
        let message = format!("the disk is too full: only {} MB are free", free >> 20);
        return Err(ApiError::Status { status: 0, message });
    }
    let name = safe_name(&transfer.name);
    let (file, part) =
        tempfile::Builder::new().suffix(".part").tempfile_in(folder).map_err(ApiError::Disk)?.into_parts();
    let mut to = Hashed { file: BufWriter::new(file), hash: Sha256::new() };
    let next_check = std::cell::Cell::new(8u64 << 20);
    let disk_full = std::cell::Cell::new(false);
    let res = client.download_file(path, &mut to, &|got| {
        if got >= next_check.get() {
            next_check.set(got.saturating_add(8 << 20));
            if free_space(folder).is_some_and(|free| free < SPARE) {
                disk_full.set(true);
                return false;
            }
        }
        progress(got)
    });
    if disk_full.get() {
        return Err(ApiError::Status { status: 0, message: "the disk is running out of free space".into() });
    }
    res?;
    to.flush().map_err(ApiError::Disk)?;
    let sum = digest.as_deref().and_then(|d| d.strip_prefix("sha256:"));
    if sum.is_some_and(|sum| !sum.eq_ignore_ascii_case(&hex(&to.hash.finalize()))) {
        return Err(ApiError::Status { status: 0, message: "the file has another checksum than on GitHub".into() });
    }
    drop(to.file);
    quarantine(&part).map_err(ApiError::Disk)?;
    let at = finish_download(part, folder, &name).map_err(ApiError::Disk)?;
    Ok(Stage::Done { at: Some(at), checked: sum.is_some() })
}

/// The kind of a file, by its name. GitHub shows it to nobody, but browsers go by it.
fn kind_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "dmg" => "application/x-apple-diskimage",
        "json" => "application/json",
        "txt" | "sha256" | "md" => "text/plain",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

/// What a release has of a file with this name.
fn same_name<'a>(release: &'a Release, name: &str) -> impl Iterator<Item = &'a ReleaseAsset> {
    let sent = name_on_github(name);
    let name = name.to_string();
    release.assets.iter().filter(move |a| a.name == name || a.name == sent)
}

/// Whether GitHub has just this file already: its answer got lost, or Oxel ended before it came.
fn is_same(old: &ReleaseAsset, mut file: File, progress: &dyn Fn(u64) -> bool) -> Result<bool, ApiError> {
    let Some(sum) = old.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) else { return Ok(false) };
    let (mut hash, mut piece) = (Sha256::new(), vec![0; 256 << 10]);
    loop {
        if !progress(0) {
            return Err(ApiError::Canceled);
        }
        match file.read(&mut piece).map_err(ApiError::Unreadable)? {
            0 => return Ok(sum.eq_ignore_ascii_case(&hex(&hash.finalize()))),
            n => hash.update(&piece[..n]),
        }
    }
}

/// Puts a file into a release. `None` if there is another one with its name.
fn upload(client: &Client, transfer: &Transfer, progress: &dyn Fn(u64) -> bool) -> Result<Option<Stage>, ApiError> {
    let Direction::Up { release: id, file, label, replace, .. } = &transfer.way else { return Err(ApiError::NotFound) };
    let done = Stage::Done { at: None, checked: false };
    // Before anything is deleted for it.
    let open = || File::open(file).map_err(ApiError::Unreadable);
    let size = open()?.metadata().map_err(ApiError::Unreadable)?.len();
    if size >= TOO_BIG {
        return Err(ApiError::Unreadable(std::io::Error::other(ONLY_SMALLER)));
    }
    let at = format!("/repos/{}/releases", transfer.repo);
    let release: Release = client.get(&format!("{at}/{id}"))?;
    for old in same_name(&release, &transfer.name) {
        // One that never arrived in full is in the way, and of no use.
        if old.state != "starter" {
            if old.size == size && is_same(old, open()?, progress)? {
                return Ok(Some(done));
            }
            if !replace {
                return Ok(None);
            }
        }
        match client.write(Method::DELETE, &format!("{at}/assets/{}", old.id), None) {
            Ok(_) | Err(ApiError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    let kind = kind_of(&transfer.name);
    let upload = Upload { to: &release.upload_url, file, name: &transfer.name, label: label.as_deref(), kind };
    match client.upload(&upload, progress) {
        Ok(_) => Ok(Some(done)),
        Err(e) => {
            clear_half(client, &at, *id, &transfer.name);
            Err(e)
        }
    }
}

/// GitHub keeps the start of a file that broke off, and shows it to nobody.
fn clear_half(client: &Client, at: &str, id: u64, name: &str) {
    let Ok(release) = client.get::<Release>(&format!("{at}/{id}")) else { return };
    for half in same_name(&release, name).filter(|a| a.state == "starter") {
        let _ = client.write(Method::DELETE, &format!("{at}/assets/{}", half.id), None);
    }
}

impl Inner {
    /// Uploads that weren't through when Oxel ended start again.
    pub(crate) fn remember_uploads(&self) {
        let saved: Vec<Transfer> = self.store.setting(SAVED).ok().flatten().unwrap_or_default();
        let mut state = self.state();
        for old in saved {
            let stage = if matches!(old.stage, Stage::Running) { Stage::Waiting } else { old.stage.clone() };
            state.transfers.add(Transfer { stage, done: 0, ..old });
        }
    }

    fn save_uploads(&self) {
        static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _save = SAVE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let open = |t: &&Transfer| t.is_upload() && !t.is_done();
        // Release `Inner::state` before writing SQLite so a long VACUUM cannot freeze UI queries.
        let list: Vec<Transfer> = self.state().transfers.list.iter().filter(open).cloned().collect();
        let _ = self.store.set_setting(SAVED, &list);
    }

    pub(crate) fn transfers_changed(&self) {
        self.save_uploads();
        self.wake.notify_all();
        self.store.announce(Change::Transfers);
    }

    /// Moves files one way, one after another, until the engine stops.
    pub(crate) fn transfer(self: &Arc<Self>, up: bool) {
        loop {
            let next = self.wait(None, |s| {
                if s.stop {
                    return Some(None);
                }
                // Accounts are only just being opened when uploads of the last time start again.
                let accounts = &s.accounts;
                let ready = |t: &&mut Transfer| {
                    t.stage == Stage::Waiting && t.is_upload() == up && accounts.contains_key(&t.account)
                };
                let next = s.transfers.list.iter_mut().find(ready)?;
                (next.stage, next.done) = (Stage::Running, 0);
                Some(Some(next.clone()))
            });
            let Some(Some(transfer)) = next else { return };
            self.transfers_changed();
            self.move_file(&transfer);
        }
    }

    fn move_file(self: &Arc<Self>, transfer: &Transfer) {
        let told = std::cell::Cell::new(Instant::now());
        let progress = |done: u64| {
            let mut state = self.state();
            if state.stop {
                return false;
            }
            // Gone means canceled.
            let Some(now) = state.transfers.get(transfer.id) else { return false };
            now.done = done;
            drop(state);
            if told.get().elapsed() >= TELL {
                told.set(Instant::now());
                self.store.announce(Change::Transfers);
            }
            true
        };
        let client = self.client(transfer.account);
        let result = client.as_ref().ok_or(ApiError::SignedOut).and_then(|client| match transfer.way {
            Direction::Up { .. } => upload(client, transfer, &progress),
            Direction::Down { .. } => download(client, transfer, &self.config.downloads, &progress).map(Some),
        });
        let stop = self.state().stop;
        if stop && result.is_err() {
            // It stays among the saved ones and starts again.
            return;
        }
        let stage = match result {
            Ok(Some(done)) => done,
            Ok(None) => Stage::Failed { why: "This release has a file with that name".into(), taken: true },
            Err(e) => Stage::Failed { why: e.to_string(), taken: false },
        };
        let is_up = transfer.is_upload() && matches!(stage, Stage::Done { .. });
        // The page of the release has the file before its row among the uploads goes. GitHub may also have one
        // that was canceled or whose answer got lost.
        if let Some(client) = client.filter(|_| transfer.is_upload() && !stop) {
            for want in [code::releases(&transfer.repo), releases::release(&transfer.repo, &transfer.tag)] {
                if self.store.page(transfer.account, &want.key()).is_ok_and(|p| p.is_some()) {
                    self.refetch(&client, transfer.account, want, None);
                }
            }
        }
        if let Some(now) = self.state().transfers.get(transfer.id) {
            if matches!(stage, Stage::Done { .. }) {
                now.done = now.size.max(now.done);
            }
            now.stage = stage;
        }
        // Of a canceled one the plan is gone too.
        if is_up {
            self.finish_release(transfer);
        }
        self.transfers_changed();
    }

    /// Does what was planned for a release, such as publishing it, once the last of its files is up.
    fn finish_release(&self, transfer: &Transfer) {
        let Direction::Up { release, .. } = transfer.way else { return };
        let next = self.state().transfers.take_plan(transfer.account, release);
        if let Some(change) = next {
            let _ = self.queue(transfer.account, &Action::Release { repo: transfer.repo.clone(), change });
        }
    }

    /// Looks for files of an earlier save before a release is saved again.
    pub(crate) fn mind_uploads(&self, account: u64, action: &mut Action) {
        let Action::Release { change: ReleaseChange::Save(save), .. } = action else { return };
        let Some(release) = save.release else { return };
        let mut state = self.state();
        save.waits = state.transfers.misses(account, release);
        if !save.publish {
            // The last file may be up before GitHub hears of this. It stays a draft all the same.
            state.transfers.plan(account, release, None);
        }
    }

    /// The files of a release that was just saved, and what happens once they are up.
    pub(crate) fn send_files_of(&self, account: u64, action: &Action, saved: &Created) {
        let Action::Release { repo, change: ReleaseChange::Save(save) } = action else { return };
        let then = save.waits_for_files().then(|| ReleaseChange::Publish {
            id: saved.number,
            tag: save.tag.clone(),
            prerelease: save.prerelease,
            latest: save.latest,
            discussion: save.discussion.clone(),
        });
        let mut state = self.state();
        state.transfers.plan(account, saved.number, then.as_ref());
        for transfer in state.transfers.list.iter_mut().filter(|t| t.is_for(account, saved.number)) {
            transfer.tag = save.tag.clone();
        }
        // The files it waited for came while this was on its way.
        let next = then.clone().filter(|_| save.files.is_empty() && !state.transfers.misses(account, saved.number));
        if next.is_some() {
            state.transfers.plan(account, saved.number, None);
        }
        drop(state);
        self.add_uploads(account, repo, &save.tag, saved.number, &save.files, then.as_ref());
        if let Some(change) = next {
            let _ = self.queue(account, &Action::Release { repo: repo.clone(), change });
        }
    }

    fn add_uploads(
        &self,
        account: u64,
        repo: &str,
        tag: &str,
        release: u64,
        files: &[NewFile],
        then: Option<&ReleaseChange>,
    ) {
        let mut state = self.state();
        for file in files {
            let size = file.path.metadata().map_or(0, |m| m.len());
            let stage =
                if size >= TOO_BIG { Stage::Failed { why: ONLY_SMALLER.into(), taken: false } } else { Stage::Waiting };
            let way = Direction::Up {
                release,
                file: file.path.clone(),
                label: file.label.clone(),
                replace: false,
                then: then.cloned(),
            };
            let (repo, tag, name) = (repo.into(), tag.into(), file.name.clone());
            state.transfers.add(Transfer { id: 0, account, repo, tag, name, size, done: 0, way, stage, origin: None });
        }
        drop(state);
        self.transfers_changed();
    }

    /// Asks `gh` who built a file. It checks GitHub's signature on the way.
    fn look_up_origin(&self, transfer: &Transfer, file: &Path) -> Origin {
        let Some(login) = self.desk.login(transfer.account) else {
            return Origin::Unknown("You are signed out".into());
        };
        let file = file.display().to_string();
        let args = ["attestation", "verify", &file, "-R", &transfer.repo, "--format", "json"];
        let said = self.desk.find().and_then(|gh| gh.run_for(Duration::from_secs(120), &args, None, &login));
        match said {
            Ok(said) if said.worked() => read_origin(&said.stdout),
            Ok(said) => Origin::Unknown(said.why().to_string()),
            Err(e) => Origin::Unknown(e.to_string()),
        }
    }
}

/// Reads `gh attestation verify --format json`.
fn read_origin(json: &[u8]) -> Origin {
    let answer: Value = serde_json::from_slice(json).unwrap_or_default();
    let by = &answer[0]["verificationResult"]["signature"]["certificate"];
    let text = |key: &str| by[key].as_str().unwrap_or_default();
    // `https://github.com/acme/rocket/.github/workflows/release.yml@refs/tags/v1`
    let workflow = text("buildConfigURI").split('@').next().unwrap_or_default();
    let workflow = workflow.find("/.github/").map_or(workflow, |at| &workflow[at + 1..]);
    match (workflow, text("sourceRepositoryDigest")) {
        ("", _) | (_, "") => Origin::Unknown("gh said something Oxel can't read".into()),
        (workflow, commit) => Origin::Known { workflow: workflow.into(), commit: commit.into() },
    }
}

impl Engine {
    /// All files on their way, and those of this session that are through.
    pub fn transfers(&self) -> Vec<Transfer> {
        self.inner.state().transfers.list.clone()
    }

    /// Adds files to a release that is there.
    pub fn upload_files(&self, account: u64, repo: &str, tag: &str, release: u64, files: &[NewFile]) {
        self.inner.add_uploads(account, repo, tag, release, files, None);
    }

    /// Loads a file into the folder for downloads.
    pub fn download(&self, account: u64, wanted: Wanted) -> u64 {
        let Wanted { repo, tag, name, size, path, digest } = wanted;
        let way = Direction::Down { path, digest };
        let (stage, origin) = (Stage::Waiting, None);
        let transfer = Transfer { id: 0, account, repo, tag, name, size, done: 0, way, stage, origin };
        let id = self.inner.state().transfers.add(transfer);
        self.inner.transfers_changed();
        id
    }

    /// Starts a failed one again. `replace` deletes the file in its way first.
    pub fn try_transfer_again(&self, id: u64, replace: bool) {
        let mut state = self.inner.state();
        if let Some(transfer) = state.transfers.get(id).filter(|t| matches!(t.stage, Stage::Failed { .. })) {
            transfer.stage = Stage::Waiting;
            if let Direction::Up { replace: now, .. } = &mut transfer.way {
                *now |= replace;
            }
        }
        drop(state);
        self.inner.transfers_changed();
    }

    /// Stops it, or forgets one that ended. The files stay where they are.
    pub fn drop_transfer(&self, id: u64) {
        let gone = {
            let list = &mut self.inner.state().transfers.list;
            list.iter().position(|t| t.id == id).map(|at| list.remove(at))
        };
        // Without this one, the others may be all.
        if let Some(gone) = gone.filter(|t| t.is_upload() && !t.is_done()) {
            self.finish_if_any_went(&gone);
        }
        self.inner.transfers_changed();
    }

    /// A release whose last missing file was taken off the list goes out, if others are up. With
    /// none, the user changed their mind about the whole thing, and it stays a draft.
    fn finish_if_any_went(&self, gone: &Transfer) {
        let Direction::Up { release, .. } = gone.way else { return };
        let went = self.inner.state().transfers.list.iter().any(|t| t.is_for(gone.account, release) && t.is_done());
        if went {
            self.inner.finish_release(gone);
        }
    }

    /// Asks `gh` which workflow built a downloaded file.
    pub fn verify(&self, id: u64) {
        let mut state = self.inner.state();
        let Some(transfer) = state.transfers.get(id) else { return };
        let Stage::Done { at: Some(file), .. } = transfer.stage.clone() else { return };
        transfer.origin = Some(Origin::Asking);
        let transfer = transfer.clone();
        drop(state);
        self.inner.store.announce(Change::Transfers);
        self.spawn(move |inner| {
            let origin = inner.look_up_origin(&transfer, &file);
            if let Some(now) = inner.state().transfers.get(transfer.id) {
                now.origin = Some(origin);
            }
            inner.store.announce(Change::Transfers);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_to_fit_with_room_to_spare() {
        assert!(too_large(1 << 30, Some(1 << 30)).is_some());
        assert!(too_large(1 << 30, Some(2 << 30)).is_none());
        assert!(too_large(0, Some(0)).is_none(), "nobody knows the size");
        assert!(too_large(1 << 30, None).is_none());
        assert!(free_space(&std::env::temp_dir()).is_none_or(|free| free > 0));
    }

    #[test]
    fn names_stay_in_the_folder() {
        for (name, safe) in
            [("../../.zshrc", "-..-.zshrc"), (".bashrc", "bashrc"), ("a/b:c", "a-b-c"), ("..", "download")]
        {
            assert_eq!(safe_name(name), safe, "{name}");
        }
        assert_eq!(name_on_github("My app (1).zip"), "My.app.1.zip");
    }

    #[test]
    fn windows_names_avoid_devices_and_forbidden_characters() {
        for (name, expected) in [
            ("con.txt", "_con.txt"),
            (".. NUL .zip ", "_NUL .zip"),
            ("Lpt²", "_Lpt²"),
            ("com10.txt", "com10.txt"),
            ("a?*|.zip.", "a---.zip"),
            ("... ", "download"),
        ] {
            assert_eq!(windows_name(name), expected);
        }
    }

    #[cfg(windows)]
    #[test]
    fn internet_mark_survives_rename() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("file.part");
        std::fs::write(&part, "data").unwrap();
        quarantine(&part).unwrap();
        std::fs::rename(part, dir.path().join("file")).unwrap();
        assert!(std::fs::read_to_string(dir.path().join("file:Zone.Identifier")).unwrap().contains("ZoneId=3"));
        assert!(free_space(dir.path()).is_some());
    }

    #[test]
    fn simultaneous_downloads_preserve_every_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        std::fs::write(folder.join("a.tar.gz"), "original").unwrap();
        let ready = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for id in 0..4 {
                let ready = &ready;
                let mut file = tempfile::NamedTempFile::new_in(folder).unwrap();
                file.write_all(&[id]).unwrap();
                scope.spawn(move || {
                    ready.wait();
                    let path = finish_download(file.into_temp_path(), folder, "a.tar.gz").unwrap();
                    assert_eq!(std::fs::read(path).unwrap(), [id]);
                });
            }
        });
        assert_eq!(std::fs::read_to_string(folder.join("a.tar.gz")).unwrap(), "original");
        let mut values: Vec<_> =
            (2..=5).map(|n| std::fs::read(folder.join(format!("a ({n}).tar.gz"))).unwrap()[0]).collect();
        values.sort();
        assert_eq!(values, [0, 1, 2, 3]);
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 5);
    }

    #[test]
    fn reads_who_built_a_file() {
        let said = br#"[{"verificationResult":{"signature":{"certificate":{
            "buildConfigURI":"https://github.com/acme/rocket/.github/workflows/release.yml@refs/tags/v1",
            "sourceRepositoryDigest":"abc123"}}}}]"#;
        let known = Origin::Known { workflow: ".github/workflows/release.yml".into(), commit: "abc123".into() };
        assert_eq!(read_origin(said), known);
        assert!(matches!(read_origin(b"[]"), Origin::Unknown(_)));
    }
}
