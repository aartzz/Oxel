//! Reading the changed files from saved answers, off the main thread.

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::Arc,
};

use github::{
    changes::{Annotation, CodeownersError, CodeownersErrors, Dependency, dependencies},
    models::{CheckRuns, CommitItem, Parent, PullFile},
};
use gpui_kit::*;
use render::{
    diff::FileDiff,
    paths::{Attributes, Dull, Owners, dull},
};
use serde::Deserialize;
use store::Store;
use sync::{Priority, Want, code, wants};

use super::{File, filter::kind, span::Span};
use crate::{hub, thread::ThreadPage};

/// Where `CODEOWNERS` can be. The first one counts.
const OWNERS: [&str; 3] = [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"];
/// These rarely change.
pub(super) const RULES_AGE: u64 = 3600;

/// The part of a commit's or a comparison's answer that matters here.
#[derive(Deserialize, Default)]
struct Changed {
    #[serde(default)]
    files: Vec<PullFile>,
    /// Only in a comparison.
    merge_base_commit: Option<Parent>,
}

#[derive(Deserialize)]
struct Team {
    slug: String,
    organization: Org,
}

#[derive(Deserialize)]
struct Org {
    login: String,
}

struct Job {
    store: Arc<Store>,
    account: u64,
    head: String,
    me: String,
    span: Span,
    quiet: bool,
    key: String,
    /// The whole pull request, whose lines can take comments.
    whole: String,
    commits: String,
    owners: Vec<String>,
    attributes: String,
    teams: String,
    checks: String,
    notes: Vec<String>,
    dependencies: String,
    owner_errors: String,
    /// The comparison of the whole pull request, for where it starts.
    comparison: String,
    /// Files that may still be the same.
    known: HashMap<String, File>,
}

struct Loaded {
    files: Vec<File>,
    commits: Vec<CommitItem>,
    kinds: Vec<(String, usize)>,
    has_owners: bool,
    owner_errors: Vec<CodeownersError>,
    notes: HashMap<String, Vec<Annotation>>,
    /// Check runs that marked lines.
    marked_by: Vec<u64>,
    has_lock: bool,
    from: Option<String>,
    /// The commit the files are of, if they say so.
    of: Option<String>,
}

/// GitHub sends no more commits of a pull request than this.
const MOST_COMMITS: usize = 250;

/// Where the commits of a pull request start, unless they don't follow each other.
fn start_of(commits: &[CommitItem]) -> Option<String> {
    let straight = commits.len() < MOST_COMMITS && commits.iter().all(|c| c.parents.len() == 1);
    commits.first().filter(|_| straight).map(|c| c.parents[0].sha.clone())
}

/// The commit that files are of: their address has it. A removed file's address has the commit before.
fn commit_of(files: &[PullFile]) -> Option<String> {
    let file = files.iter().find(|f| f.status != "removed" && f.blob_url.contains("/blob/"))?;
    let sha = file.blob_url.split("/blob/").nth(1)?.split('/').next()?;
    (sha.len() >= 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sha.into())
}

/// GitHub's diff as it shows: without whitespace changes, and with the lines around it that were asked for.
pub(super) fn reshape(sent: &FileDiff, quiet: bool, text: Option<&str>, shown: &[Range<u32>]) -> Option<FileDiff> {
    let bare = quiet.then(|| sent.without_whitespace());
    if shown.is_empty() {
        return Some(bare.unwrap_or_else(|| sent.clone()));
    }
    bare.as_ref().unwrap_or(sent).widen(text?, shown)
}

impl Job {
    fn files(&self, key: &str, span: &Span) -> Option<Vec<PullFile>> {
        match span {
            Span::All => self.store.list(self.account, key).ok().flatten(),
            Span::Some { .. } => {
                let mut page = self.store.page(self.account, key).ok().flatten()?;
                let mut files = serde_json::from_str::<Changed>(&page.body).ok()?.files;
                for n in 2.. {
                    if page.next.is_none() {
                        break;
                    }
                    // Later pages may still be loading.
                    let Some(more) = self.store.page(self.account, &format!("{key}#{n}")).ok().flatten() else { break };
                    files.extend(serde_json::from_str::<Changed>(&more.body).unwrap_or_default().files);
                    page = more;
                }
                Some(files)
            }
        }
    }

    /// The commit whose files are the old ones.
    fn from(&self, commits: &[CommitItem]) -> Option<String> {
        let merge_base = |key: &str| {
            let page = self.text(key)?;
            Some(serde_json::from_str::<Changed>(&page).ok()?.merge_base_commit?.sha)
        };
        match &self.span {
            Span::All => start_of(commits).or_else(|| merge_base(&self.comparison)),
            Span::Some { base, first, last, .. } if first == last => Some(base.clone()),
            Span::Some { base, .. } => merge_base(&self.key).or_else(|| Some(base.clone())),
        }
    }

    fn text(&self, key: &str) -> Option<String> {
        Some(self.store.page(self.account, key).ok().flatten()?.body)
    }

    /// The names under which the user can own files, in lower case.
    fn names(&self) -> Vec<String> {
        let teams: Vec<Team> = self.store.list(self.account, &self.teams).ok().flatten().unwrap_or_default();
        let teams = teams.iter().map(|t| format!("@{}/{}", t.organization.login, t.slug).to_lowercase());
        teams.chain([format!("@{}", self.me.to_lowercase())]).collect()
    }

    fn run(mut self) -> Option<Loaded> {
        let sent = self.files(&self.key, &self.span)?;
        let of = commit_of(&sent).filter(|_| self.span == Span::All);
        let owners = self.owners.iter().find_map(|key| self.text(key)).map(|text| Owners::parse(&text));
        let attributes = self.text(&self.attributes).map(|text| Attributes::parse(&text)).unwrap_or_default();
        let names = self.names();
        let commits: Vec<CommitItem> = self.store.list(self.account, &self.commits).ok().flatten().unwrap_or_default();
        let from = self.from(&commits);
        let at_head = matches!(&self.span, Span::Some { last, .. } if *last == self.head);
        let whole = at_head.then(|| self.files(&self.whole, &Span::All)).flatten().unwrap_or_default();
        // Lines of another push don't count.
        let whole = if commit_of(&whole).is_some_and(|of| of != self.head) { vec![] } else { whole };
        let whole: HashMap<_, _> = whole
            .into_iter()
            .map(|f| (f.filename, FileDiff::parse(f.patch.unwrap_or_default().into()).limits()))
            .collect();

        let runs: CheckRuns = self.store.page_as(self.account, &self.checks).ok().flatten().unwrap_or_default();
        let marked_by = runs.check_runs.iter().filter(|r| r.output.annotations_count > 0).map(|r| r.id).collect();
        let mut notes = HashMap::<String, Vec<Annotation>>::new();
        // They are about the newest commit.
        for key in self.notes.iter().filter(|_| self.span.end(&self.head) == self.head) {
            for note in self.store.list::<Annotation>(self.account, key).ok().flatten().unwrap_or_default() {
                notes.entry(note.path.clone()).or_default().push(note);
            }
        }
        let changes = self.store.list(self.account, &self.dependencies).ok().flatten().unwrap_or_default();
        let mut packages = HashMap::<String, Vec<Dependency>>::new();
        for package in dependencies(changes).into_iter().filter(|_| self.span == Span::All) {
            packages.entry(package.manifest.clone()).or_default().push(package);
        }
        let errors: Option<CodeownersErrors> = self.store.page_as(self.account, &self.owner_errors).ok().flatten();

        let mut kinds = BTreeMap::<String, usize>::new();
        let mut files = Vec::with_capacity(sent.len());
        for mut info in sent {
            let patch = info.patch.take().unwrap_or_default();
            *kinds.entry(kind(&info.filename).to_string()).or_default() += 1;
            let known = self.known.remove(&info.filename).filter(|f| *f.sent.text == *patch);
            let mut file = known.unwrap_or_else(|| {
                let sent = Arc::new(FileDiff::parse(patch.into()));
                let diff = if self.quiet { Arc::new(sent.without_whitespace()) } else { sent.clone() };
                File::new(sent, diff)
            });
            file.limits = Arc::new(self.span.limits(&self.head, &file.sent, whole.get(&info.filename)));
            file.dull = dull(&info.filename, &attributes);
            file.owners = owners.as_ref().map(|o| o.of(&info.filename).to_vec()).unwrap_or_default();
            file.mine = file.owners.iter().any(|o| names.contains(&o.to_lowercase()));
            file.packages = packages.remove(&info.filename).unwrap_or_default().into();
            file.info = info;
            files.push(file);
        }
        let has_lock = files.iter().any(|f| f.dull == Some(Dull::Lock));
        Some(Loaded {
            files,
            commits,
            kinds: kinds.into_iter().collect(),
            has_owners: owners.is_some(),
            owner_errors: errors.unwrap_or_default().errors,
            notes,
            marked_by,
            has_lock,
            from,
            of,
        })
    }
}

impl ThreadPage {
    fn rules(&self) -> (Vec<Want>, Want, Want) {
        let repo = &self.subject.repo;
        let base = self.model.pull.as_ref().map(|p| p.base.name.clone()).unwrap_or_default();
        let raw = |path: &str| code::blob_raw(repo, &base, path);
        (OWNERS.map(raw).into(), raw(".gitattributes"), wants::my_teams())
    }

    fn dependency_changes(&self) -> Want {
        let base = self.model.pull.as_ref().map(|p| p.base.sha.clone()).unwrap_or_default();
        wants::dependency_changes(&self.subject.repo, &base, self.model.sha())
    }

    fn owners_check(&self) -> Want {
        let base = self.model.pull.as_ref().map(|p| p.base.name.clone()).unwrap_or_default();
        wants::codeowners_errors(&self.subject.repo, &base)
    }

    /// Asks for what isn't the list of files. Most repositories don't have all of it, which is no error.
    pub(in crate::thread) fn ask_file_rules(&mut self, cx: &App) {
        if self.model.pull.is_none() {
            return;
        }
        let (owners, attributes, teams) = self.rules();
        for want in owners.into_iter().chain([attributes, teams]) {
            self.want_aside(want, RULES_AGE, cx);
        }
    }

    /// Like `want`, for something whose errors don't matter to the page.
    pub(super) fn want_aside(&mut self, want: Want, max_age: u64, cx: &App) {
        let Some(state) = &mut self.files else { return };
        state.aside.insert(want.key());
        hub(cx).read(cx).engine.want(self.subject.account, want, Priority::Now, max_age);
    }

    /// Whether a saved answer matters only to this tab.
    pub(in crate::thread) fn is_files_key(&self, key: &str) -> bool {
        let Some(state) = &self.files else { return false };
        state.aside.contains(key)
            || key == state.span.want(&self.subject).key()
            || key == Span::All.want(&self.subject).key()
    }

    pub(in crate::thread) fn load_files(&mut self, cx: &mut Context<Self>) {
        // The base branch wasn't known when the tab opened.
        if self.files.as_ref().is_some_and(|s| s.aside.is_empty()) {
            self.ask_file_rules(cx);
        }
        let me = hub(cx).read(cx).account(self.subject.account).map(|a| a.login.clone()).unwrap_or_default();
        let (owners, attributes, teams) = self.rules();
        // What is saved now may be newer than what shows.
        let Some(state) = self.files.as_ref().filter(|s| !s.news) else { return };
        let as_now = state.made_for == (state.span.clone(), state.quiet);
        let job = Job {
            store: hub(cx).read(cx).store.clone(),
            account: self.subject.account,
            head: self.model.sha().to_string(),
            me,
            span: state.span.clone(),
            quiet: state.quiet,
            key: state.span.want(&self.subject).key(),
            whole: Span::All.want(&self.subject).key(),
            commits: wants::commits(&self.subject.repo, self.subject.number).key(),
            owners: owners.iter().map(Want::key).collect(),
            attributes: attributes.key(),
            teams: teams.key(),
            checks: wants::check_runs(&self.subject.repo, self.model.sha()).key(),
            notes: state.marked_by.iter().map(|id| wants::annotations(&self.subject.repo, *id).key()).collect(),
            dependencies: self.dependency_changes().key(),
            owner_errors: self.owners_check().key(),
            comparison: self.merge_base_want().map(|want| want.key()).unwrap_or_default(),
            known: match as_now {
                true => state.files.iter().map(|f| (f.info.filename.clone(), f.clone())).collect(),
                false => HashMap::new(),
            },
        };
        let (changes, errors) = (self.dependency_changes(), self.owners_check());
        let made_for = (job.span.clone(), job.quiet);
        let load = cx.background_spawn(async move { job.run() });
        let task = cx.spawn(async move |this, cx| {
            let Some(loaded) = load.await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(state) = &mut this.files else { return };
                // Something else was picked meanwhile, and is loading.
                if made_for != (state.span.clone(), state.quiet) {
                    return;
                }
                if !this.takes_files(&loaded.files, loaded.of.as_deref(), cx) {
                    cx.notify();
                    return;
                }
                let Some(state) = &mut this.files else { return };
                let mut files = loaded.files;
                if state.made_for == made_for {
                    let mut current: HashMap<String, File> =
                        state.files.drain(..).map(|f| (f.info.filename.clone(), f)).collect();
                    for file in &mut files {
                        // Colors and lines around the changes may have come while this was loading.
                        if let Some(now) = current.remove(&file.info.filename)
                            && Arc::ptr_eq(&now.sent, &file.sent)
                        {
                            file.keep(now);
                        }
                    }
                }
                state.queue.clear();
                files.iter_mut().for_each(|f| f.asked = f.colors.is_some());
                (state.files, state.loaded, state.made_for) = (files, true, made_for);
                (state.commits, state.kinds) = (loaded.commits.into(), loaded.kinds.into());
                state.has_owners = loaded.has_owners;
                (state.from, state.of) = (loaded.from, loaded.of);
                (state.notes, state.owner_errors) = (loaded.notes, loaded.owner_errors);
                state.order = None;
                let end = this.shown_commit();
                let Some(state) = &mut this.files else { return };
                state.forget_rich(&end, false);
                let new_marks = state.marked_by != loaded.marked_by;
                state.marked_by = loaded.marked_by.clone();
                if new_marks {
                    for id in loaded.marked_by {
                        this.want_aside(wants::annotations(&this.subject.repo, id), RULES_AGE, cx);
                    }
                    // Those of another commit may be saved already.
                    this.load_files(cx);
                }
                // Each is asked for once, and only where it says something.
                for want in
                    [loaded.has_lock.then_some(changes), loaded.has_owners.then_some(errors)].into_iter().flatten()
                {
                    if this.files.as_ref().is_some_and(|s| !s.aside.contains(&want.key())) {
                        this.want_aside(want, RULES_AGE, cx);
                    }
                }
                this.arrange_files(cx);
            });
        });
        if let Some(state) = &mut self.files {
            state.load_task = Some(task);
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn files_say_which_commit_they_are_of() {
        let sha = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
        let file = |status: &str, url: String| PullFile { status: status.into(), blob_url: url, ..Default::default() };
        let at = |rev: &str| format!("https://github.com/o/r/blob/{rev}/a%2Fblob%2Fb.rs");
        // GitHub names another commit for a removed file.
        let files = [file("removed", at(&"0".repeat(40))), file("modified", at(sha))];
        assert_eq!(commit_of(&files).as_deref(), Some(sha));
        assert_eq!(commit_of(&files[..1]), None);
        assert_eq!(commit_of(&[file("added", at("main"))]), None);
        assert_eq!(commit_of(&[file("added", String::new())]), None);
    }
}
