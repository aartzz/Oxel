//! Searches clones on this Mac, off the main thread, and hands over files as they are found.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use async_channel::{Receiver, unbounded};
use git::{FoundLine, Repo, Search, StopSearch};
use gpui_kit::*;

use super::code_query::CodeQuery;
use crate::{CloneInfo, Route, hub, local::util::open_in_editor};

/// A search stops after so many lines with a match.
pub(super) const MOST: usize = 10_000;
/// Found files wait this long for others, so the page isn't drawn for each one.
const TOGETHER: Duration = Duration::from_millis(40);

/// A clone to search in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub path: PathBuf,
    /// What the clone is called in the results.
    pub name: String,
    /// `owner/name` on GitHub.
    pub repo: Option<String>,
    /// The first of these that exists is searched, the files on disk if none does.
    pub revs: Vec<String>,
}

impl Place {
    pub fn of(clone: &CloneInfo) -> Self {
        let name = clone.github.clone().unwrap_or_else(|| clone.name.clone());
        Self { path: clone.path.clone(), name, repo: clone.github.clone(), revs: vec![] }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FoundFile {
    pub place: Arc<Place>,
    /// What was searched. `None` for the files on disk.
    pub rev: Option<String>,
    pub path: String,
    pub lines: Vec<FoundLine>,
}

impl FoundFile {
    /// How many lines have a match.
    pub fn count(&self) -> usize {
        self.lines.iter().filter(|line| !line.hits.is_empty()).count()
    }

    pub fn first(&self) -> usize {
        self.lines.iter().find(|line| !line.hits.is_empty()).map_or(1, |line| line.line)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum News {
    Files(Vec<FoundFile>),
    /// There is more than [`MOST`] lines.
    TooMany,
    Problem(String),
}

/// A search that goes on until this is dropped.
#[derive(Default, Clone)]
struct Stopper {
    stopped: Arc<AtomicBool>,
    now: Arc<Mutex<Option<StopSearch>>>,
}

pub(super) struct Running(Stopper);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Relaxed);
        // Dropping what is inside ends git.
        if let Ok(mut now) = self.0.now.lock() {
            now.take();
        }
    }
}

/// Starts a search. The channel closes when everything is searched.
pub(super) fn start(places: Vec<Place>, search: Search, query: CodeQuery, cx: &App) -> (Receiver<News>, Running) {
    let (tell, news) = unbounded();
    let stopper = Stopper::default();
    let running = Running(stopper.clone());
    cx.background_spawn(async move {
        look(places, &search, &query, &stopper, &mut |news| tell.try_send(news).is_ok());
    })
    .detach();
    (news, running)
}

fn look(places: Vec<Place>, search: &Search, query: &CodeQuery, stopper: &Stopper, tell: &mut dyn FnMut(News) -> bool) {
    let mut left = MOST;
    for place in places {
        if stopper.stopped.load(Ordering::Relaxed) {
            return;
        }
        let place = Arc::new(place);
        // A clone that was deleted in the meantime has nothing to find.
        let Ok(repo) = Repo::open(&place.path) else { continue };
        let rev = place.revs.iter().find(|rev| repo.tree(rev, "").is_ok()).cloned();
        let search = Search { rev: rev.clone(), ..search.clone() };
        let (mut lines, stop) = match repo.search(&search) {
            Ok(started) => started,
            Err(problem) => {
                tell(News::Problem(problem.to_string()));
                return;
            }
        };
        if let Ok(mut now) = stopper.now.lock() {
            *now = Some(stop);
        }
        // Stopped between the look at the start and now.
        if stopper.stopped.load(Ordering::Relaxed) {
            stopper.now.lock().ok().and_then(|mut now| now.take());
            return;
        }
        let mut files: Vec<FoundFile> = vec![];
        let mut told = None::<Instant>;
        for line in lines.by_ref() {
            if !query.fits(&line.path) {
                continue;
            }
            if files.last().is_none_or(|file| file.path != line.path) {
                if !files.is_empty() && told.is_none_or(|told| told.elapsed() > TOGETHER) {
                    if !tell(News::Files(std::mem::take(&mut files))) {
                        return;
                    }
                    told = Some(Instant::now());
                }
                files.push(FoundFile {
                    place: place.clone(),
                    rev: rev.clone(),
                    path: line.path.clone(),
                    lines: vec![],
                });
            }
            if !line.hits.is_empty() {
                if left == 0 {
                    files.retain(|file| file.count() > 0);
                    tell(News::Files(files));
                    tell(News::TooMany);
                    return;
                }
                left -= 1;
            }
            files.last_mut().expect("a file was just added").lines.push(line);
        }
        if stopper.stopped.load(Ordering::Relaxed) {
            return;
        }
        if !files.is_empty() && !tell(News::Files(files)) {
            return;
        }
        if let Some(problem) = lines.problem() {
            tell(News::Problem(problem.to_string()));
            return;
        }
    }
}

/// The line with the same text that is nearest to where it was found.
fn same_line(text: &str, line: usize, wanted: &str) -> usize {
    let same = text.lines().enumerate().filter(|(_, l)| l.contains(wanted)).map(|(i, _)| i + 1);
    same.min_by_key(|at| at.abs_diff(line)).unwrap_or(line)
}

/// The page on GitHub for a line that was found in a clone. `None` if GitHub doesn't have the file.
pub(super) fn on_github(file: &FoundFile, line: usize) -> Option<Route> {
    let name = file.place.repo.clone()?;
    let repo = Repo::open(&file.place.path).ok()?;
    let branches = repo.branches().ok()?;
    let full = |b: &git::Branch| match &b.remote {
        Some(remote) => format!("{remote}/{}", b.name),
        None => b.name.clone(),
    };
    let searched = branches.iter().find(|b| match &file.rev {
        Some(rev) => full(b) == *rev,
        None => b.is_head && b.remote.is_none(),
    });
    // The branch as it was last fetched, such as `origin/main`.
    let there = match searched {
        Some(b) if b.remote.is_some() => Some(full(b)),
        Some(b) => b.upstream.clone(),
        // A tag or a commit is the same on both sides.
        None => None,
    };
    let (rev, known) = match (&there, &file.rev) {
        (Some(there), _) => (there.split_once('/')?.1.to_string(), there.clone()),
        (None, Some(rev)) if searched.is_none() => (rev.clone(), rev.clone()),
        _ => (String::new(), "origin/HEAD".into()),
    };
    let text = String::from_utf8(repo.blob(&known, &file.path).ok()?).ok()?;
    let wanted = file.lines.iter().find(|l| l.line == line).map_or("", |l| l.text.trim());
    let at = same_line(&text, line, wanted);
    Some(Route::Lines { repo: name, rev, path: file.path.clone(), from: at, to: at })
}

/// Opens a found line: its page if GitHub has the file, the user's editor otherwise.
pub(super) fn open(account: u64, file: FoundFile, line: usize, background: bool, cx: &mut App) {
    let route = cx.background_spawn(async move { (on_github(&file, line), file) });
    cx.spawn(async move |cx| {
        let (route, file) = route.await;
        cx.update(|cx| match route {
            Some(route) => hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx)),
            None => edit(&file, line, cx),
        });
    })
    .detach();
}

pub(super) fn edit(file: &FoundFile, line: usize, cx: &App) {
    let editor = hub(cx).read(cx).settings.git.editor.clone();
    let _ = open_in_editor(&editor, &file.place.path.join(&file.path), Some(line));
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use std::{fs, path::Path, process::Command};

    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let set = ["-c", "user.name=Test", "-c", "user.email=test@oxel.dev", "-c", "commit.gpgsign=false"];
        let out = Command::new("git").current_dir(dir).args(set).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A clone whose file is two lines longer on disk than on GitHub, with a new file beside it.
    fn clone(dir: &Path) -> Place {
        let (there, here) = (dir.join("there"), dir.join("here"));
        fs::create_dir_all(there.join("src")).unwrap();
        git(&there, &["init", "-q", "-b", "main"]);
        fs::write(there.join("src/a.rs"), "fn rocket() {}\nfn other() {}\n").unwrap();
        git(&there, &["add", "."]);
        git(&there, &["commit", "-qm", "One"]);
        git(dir, &["clone", "-q", "there", "here"]);
        fs::write(here.join("src/a.rs"), "\n\nfn rocket() {}\nfn other() {}\n").unwrap();
        fs::write(here.join("new.rs"), "fn rocket() {}\n").unwrap();
        Place { path: here, name: "acme/rocket".into(), repo: Some("acme/rocket".into()), revs: vec![] }
    }

    fn found(places: Vec<Place>, text: &str, typed: &str) -> (Vec<FoundFile>, Vec<News>) {
        let (mut files, mut rest) = (vec![], vec![]);
        let search = Search { text: text.into(), ..Search::default() };
        look(places, &search, &CodeQuery::parse(typed), &Stopper::default(), &mut |news| {
            match news {
                News::Files(more) => files.extend(more),
                other => rest.push(other),
            }
            true
        });
        files.sort_by(|a, b| a.path.cmp(&b.path));
        (files, rest)
    }

    #[test]
    fn a_found_line_leads_to_the_same_line_on_github() {
        let dir = tempfile::tempdir().unwrap();
        let place = clone(dir.path());
        let (files, rest) = found(vec![place.clone()], "rocket", "");
        assert!(rest.is_empty());
        assert_eq!(files.iter().map(|f| (&*f.path, f.first())).collect::<Vec<_>>(), [("new.rs", 1), ("src/a.rs", 3)]);
        // GitHub doesn't have the new file.
        assert_eq!(on_github(&files[0], 1), None);
        let route = |rev: &str| {
            let (repo, path) = ("acme/rocket".into(), "src/a.rs".into());
            Some(Route::Lines { repo, rev: rev.into(), path, from: 1, to: 1 })
        };
        assert_eq!(on_github(&files[1], 3), route("main"));

        // A branch that isn't there is passed over.
        let revs = vec!["origin/gone".into(), "origin/main".into()];
        let (files, _) = found(vec![Place { revs, ..place }], "rocket", "path:src");
        assert_eq!((files.len(), files[0].first(), files[0].rev.as_deref()), (1, 1, Some("origin/main")));
        assert_eq!(on_github(&files[0], 1), route("main"));
    }

    #[test]
    fn a_search_ends_after_ten_thousand_lines() {
        let dir = tempfile::tempdir().unwrap();
        let place = clone(dir.path());
        fs::write(place.path.join("many.txt"), "rocket\n".repeat(MOST + 5)).unwrap();
        let (files, rest) = found(vec![place], "rocket", "");
        assert_eq!(files.iter().map(FoundFile::count).sum::<usize>(), MOST);
        assert_eq!(rest, [News::TooMany]);
    }

    #[test]
    fn a_deleted_clone_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let place = clone(dir.path());
        let gone = Place { path: "/nowhere".into(), ..place.clone() };
        assert_eq!(found(vec![gone, place], "other", "").0.len(), 1);
    }
}
