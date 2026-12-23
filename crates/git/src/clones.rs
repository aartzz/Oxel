use crate::remote::{Progress, Remote};
use crate::run::{run_git_progress, validate_name};
use crate::{GitError, Repo, Result};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher as NotifyWatcher};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub locked: bool,
}

/// Active filesystem watcher. Stops watching when dropped.
pub struct Watcher {
    _watcher: RecommendedWatcher,
    stop_tx: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Repo {
    /// Clones `url` into `dir` with progress reporting.
    pub fn clone(url: &str, dir: impl AsRef<Path>, progress: &mut dyn FnMut(Progress)) -> Result<Self> {
        validate_name(url, "clone url")?;
        let target = dir.as_ref();
        let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let args: Vec<OsString> = vec![
            "clone".into(),
            "--progress".into(),
            "--".into(),
            OsString::from(url),
            target.as_os_str().to_os_string(),
        ];
        run_git_progress(parent, args, progress)?;
        Self::open(target)
    }

    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        let out = self.git_read(["worktree", "list", "--porcelain"])?;
        Ok(parse_worktree_porcelain(&out.stdout_string()))
    }

    pub fn add_worktree(&self, path: impl AsRef<Path>, branch: &str) -> Result<()> {
        validate_name(branch, "branch name")?;
        let args: Vec<OsString> =
            vec!["worktree".into(), "add".into(), path.as_ref().as_os_str().to_os_string(), OsString::from(branch)];
        self.git_write(args)?;
        Ok(())
    }

    pub fn remove_worktree(&self, path: impl AsRef<Path>, force: bool) -> Result<()> {
        let mut args: Vec<OsString> = vec!["worktree".into(), "remove".into()];
        if force {
            args.push("--force".into());
        }
        args.push(path.as_ref().as_os_str().to_os_string());
        self.git_write(args)?;
        Ok(())
    }

    /// Watches the working tree and `.git` directory, firing `callback` at most once every 200 ms.
    /// Ignores `.git/objects`, `.git/oxel`, and `*.lock` files.
    pub fn watch(&self, callback: Box<dyn Fn() + Send + Sync>) -> Result<Watcher> {
        let (event_tx, event_rx) = mpsc::channel::<()>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(event) = res
                && event.paths.iter().any(|p| !is_ignored_watch_path(p))
            {
                let _ = event_tx.send(());
            }
        })
        .map_err(|e| GitError::Gix(format!("watcher init failed: {e}")))?;

        watcher
            .watch(self.path(), RecursiveMode::Recursive)
            .map_err(|e| GitError::Gix(format!("watch workdir failed: {e}")))?;
        if !self.git_dir().starts_with(self.path()) {
            watcher
                .watch(self.git_dir(), RecursiveMode::Recursive)
                .map_err(|e| GitError::Gix(format!("watch git_dir failed: {e}")))?;
        }

        let thread = std::thread::spawn(move || {
            let interval = Duration::from_millis(200);
            let mut last_fired: Option<Instant> = None;
            let mut pending = false;

            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                let timeout = if pending {
                    last_fired.map(|t| interval.saturating_sub(t.elapsed())).unwrap_or(Duration::ZERO)
                } else {
                    Duration::from_millis(100)
                };

                match event_rx.recv_timeout(timeout) {
                    Ok(()) => {
                        while event_rx.try_recv().is_ok() {}
                        pending = true;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }

                if pending && last_fired.is_none_or(|t| t.elapsed() >= interval) {
                    callback();
                    last_fired = Some(Instant::now());
                    pending = false;
                }
            }
        });

        Ok(Watcher { _watcher: watcher, stop_tx: Some(stop_tx), thread: Some(thread) })
    }
}

/// Scans `roots` up to `max_depth` for git repositories without following symlinks.
/// Skips `node_modules`, `target`, `Library`, and hidden directories, and does not descend into repos.
pub fn find_clones(roots: &[PathBuf], max_depth: usize) -> Vec<(PathBuf, Vec<Remote>)> {
    let mut found = Vec::new();
    for root in roots {
        scan_dir(root, 0, max_depth, &mut found);
    }
    found
}

fn scan_dir(dir: &Path, depth: usize, max_depth: usize, found: &mut Vec<(PathBuf, Vec<Remote>)>) {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return;
    }

    if dir.join(".git").exists() {
        if let Ok(repo) = Repo::open(dir) {
            let remotes = repo.remotes().unwrap_or_default();
            found.push((dir.to_path_buf(), remotes));
        }
        return;
    }

    if depth >= max_depth {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if should_skip_dir(&name_str) {
            continue;
        }
        let path = entry.path();
        if let Ok(m) = fs::symlink_metadata(&path)
            && m.is_dir()
            && !m.file_type().is_symlink()
        {
            scan_dir(&path, depth + 1, max_depth, found);
        }
    }
}

fn should_skip_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "Library")
}

fn is_ignored_watch_path(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) == Some("lock") {
        return true;
    }
    let comps: Vec<&str> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    for pair in comps.windows(2) {
        if pair[0] == ".git" && matches!(pair[1], "objects" | "oxel") {
            return true;
        }
    }
    false
}

fn parse_worktree_porcelain(output: &str) -> Vec<Worktree> {
    let mut result = Vec::new();
    let mut cur: Option<Worktree> = None;

    for line in output.lines() {
        if line.is_empty() {
            if let Some(wt) = cur.take() {
                result.push(wt);
            }
            continue;
        }
        if let Some(p) = line.strip_prefix("worktree ") {
            if let Some(wt) = cur.take() {
                result.push(wt);
            }
            cur = Some(Worktree { path: PathBuf::from(p), branch: None, oid: None, locked: false });
        } else if let Some(wt) = cur.as_mut() {
            if let Some(oid) = line.strip_prefix("HEAD ") {
                wt.oid = Some(oid.to_owned());
            } else if let Some(br) = line.strip_prefix("branch ") {
                wt.branch = Some(br.strip_prefix("refs/heads/").unwrap_or(br).to_owned());
            } else if line == "locked" || line.starts_with("locked ") {
                wt.locked = true;
            }
        }
    }
    if let Some(wt) = cur {
        result.push(wt);
    }
    result
}
