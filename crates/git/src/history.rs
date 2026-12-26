use crate::run::validate_name;
use crate::{GitError, Repo, Result};
use gix::ObjectId;
use gix::objs::tree::EntryKind;
use gix::revision::walk::Sorting;
use gix::traverse::commit::simple::CommitTimeOrder;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::ffi::OsString;

#[derive(Debug, Clone)]
pub struct CommitOptions {
    pub message: String,
    pub amend: bool,
    pub sign: Option<bool>,
    pub all: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LogOptions {
    pub from: Vec<String>,
    pub all: bool,
    pub path: Option<String>,
    pub skip: usize,
    pub limit: usize,
    pub search: Option<String>,
    /// Full ref names (`refs/heads/...`, `refs/remotes/...`, `refs/tags/...`), or short names as `Commit::refs`
    /// names them. HEAD's commit shows anyway.
    pub hidden: Vec<String>,
    pub first_parent: bool,
    /// Follows only first parents, except of the merges in here. A branch that such a merge took in isn't shown,
    /// unless it is HEAD, `main`, `master` or the default branch of a remote.
    pub collapse: Option<HashSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpushed {
    pub oids: HashSet<String>,
    /// Whether these are all, and not only the newest.
    pub all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub subject: String,
    pub body: String,
    pub refs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeEntryKind {
    Dir,
    File,
    Link,
    Submodule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub name: String,
    pub path: String,
    pub kind: TreeEntryKind,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameLine {
    pub subject: String,
    pub committed: bool,
    pub oid: String,
    pub author: String,
    pub time: i64,
    pub line: usize,
    pub text: String,
}

impl CommitOptions {
    pub(crate) fn args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec!["commit".into()];
        if self.amend {
            args.push("--amend".into());
        }
        if self.all {
            args.push("-a".into());
        }
        match self.sign {
            Some(true) => args.push("-S".into()),
            Some(false) => args.push("--no-gpg-sign".into()),
            None => {}
        }
        args.push("-m".into());
        args.push(OsString::from(&self.message));
        args
    }
}

impl Repo {
    /// Creates a commit and records the branch move in the undo log. Returns the new commit OID.
    pub fn commit(&self, opts: &CommitOptions) -> Result<String> {
        let before = self.branch_to_commit_on();
        self.git_write(opts.args())?;
        self.record_commit(opts.amend, before);

        let head = self.head()?;
        head.oid.ok_or_else(|| GitError::Gix("HEAD has no commit after commit".into()))
    }

    /// Full commit message of HEAD, or `None` on an unborn branch.
    pub fn last_message(&self) -> Result<Option<String>> {
        let repo = self.open_gix()?;
        let Ok(head_id) = repo.head_id() else {
            return Ok(None);
        };
        let commit = repo.find_commit(head_id.detach()).map_err(|e| GitError::Gix(e.to_string()))?;
        let raw = commit.message_raw().map_err(|e| GitError::Gix(e.to_string()))?;
        Ok(Some(String::from_utf8_lossy(raw.as_ref()).into_owned()))
    }

    /// Walks commit history in-process with `gix`.
    pub fn log(&self, opts: &LogOptions) -> Result<Vec<Commit>> {
        let repo = self.open_gix()?;
        let (ref_map, protected) = log_refs(&repo, &opts.hidden)?;
        let tips = resolve_log_tips(&repo, opts, &ref_map)?;
        if tips.is_empty() {
            return Ok(Vec::new());
        }

        let walk: Box<dyn Iterator<Item = Result<ObjectId>> + '_> = if opts.first_parent || opts.collapse.is_some() {
            Box::new(filtered_walk(&repo, tips, protected, opts)?)
        } else {
            let walk = repo
                .rev_walk(tips)
                .sorting(Sorting::ByCommitTime(CommitTimeOrder::NewestFirst))
                .all()
                .map_err(|e| GitError::Gix(e.to_string()))?;
            Box::new(walk.map(|info| info.map(|i| i.id).map_err(|e| GitError::Gix(e.to_string()))))
        };

        let search_lower = opts.search.as_deref().map(str::to_lowercase);
        let mut results = Vec::new();
        let mut matched = 0usize;

        for id in walk {
            let id = id?;
            if matched < opts.skip && opts.path.is_none() && opts.search.is_none() {
                matched += 1;
                continue;
            }
            let commit = repo.find_commit(id).map_err(|e| GitError::Gix(e.to_string()))?;

            if let Some(ref filter_path) = opts.path
                && !commit_touches_path(&repo, &commit, filter_path)
            {
                continue;
            }

            let entry = build_commit(&commit, &ref_map)?;
            if let Some(ref query) = search_lower
                && !matches_search(&entry, query)
            {
                continue;
            }

            if matched < opts.skip {
                matched += 1;
                continue;
            }
            matched += 1;
            results.push(entry);
            if opts.limit > 0 && results.len() >= opts.limit {
                break;
            }
        }
        Ok(results)
    }

    /// Commits of local branches and HEAD that no remote has, as far as this clone knows. `None` without any remote
    /// branch, because then nothing can be said.
    pub fn unpushed(&self, most: usize) -> Result<Option<Unpushed>> {
        let remote = self.git_read(["for-each-ref", "--count=1", "--format=%(refname)", "refs/remotes/"])?;
        if remote.stdout.is_empty() {
            return Ok(None);
        }
        let count = format!("--max-count={}", most.saturating_add(1).min(i32::MAX as usize));
        let mut args = vec!["rev-list", &count, "--branches"];
        if self.open_gix()?.head_id().is_ok() {
            args.push("HEAD");
        }
        args.extend(["--not", "--remotes"]);
        let output = self.git_read(args)?.stdout_string();
        let mut lines = output.lines();
        let oids = lines.by_ref().take(most).map(str::to_owned).collect();
        Ok(Some(Unpushed { oids, all: lines.next().is_none() }))
    }

    /// Lists entries in a directory of a tree at `rev` (use `""` for the repository root).
    pub fn tree(&self, rev: &str, dir: &str) -> Result<Vec<TreeEntry>> {
        validate_name(rev, "revision")?;
        let repo = self.open_gix()?;
        let root_tree = resolve_tree(&repo, rev)?;
        let dir_clean = dir.trim_matches('/');
        let target_tree = if dir_clean.is_empty() {
            root_tree
        } else {
            let entry = root_tree
                .lookup_entry_by_path(dir_clean)
                .map_err(|e| GitError::Gix(e.to_string()))?
                .ok_or_else(|| GitError::NotFound(format!("{rev}:{dir_clean}")))?;
            repo.find_tree(entry.object_id()).map_err(|e| GitError::Gix(e.to_string()))?
        };

        let mut entries = Vec::new();
        for item in target_tree.iter() {
            let item = item.map_err(|e| GitError::Gix(e.to_string()))?;
            let name = String::from_utf8_lossy(item.filename().as_ref()).into_owned();
            let path = if dir_clean.is_empty() { name.clone() } else { format!("{dir_clean}/{name}") };
            let kind = match item.mode().kind() {
                EntryKind::Tree => TreeEntryKind::Dir,
                EntryKind::Link => TreeEntryKind::Link,
                EntryKind::Commit => TreeEntryKind::Submodule,
                EntryKind::Blob | EntryKind::BlobExecutable => TreeEntryKind::File,
            };
            let size = if kind == TreeEntryKind::File || kind == TreeEntryKind::Link {
                repo.find_header(item.oid()).map(|h| h.size()).unwrap_or(0)
            } else {
                0
            };
            entries.push(TreeEntry { name, path, kind, size });
        }
        Ok(entries)
    }

    /// Reads the raw bytes of a blob at `rev:path`.
    pub fn blob(&self, rev: &str, path: &str) -> Result<Vec<u8>> {
        validate_name(rev, "revision")?;
        let repo = self.open_gix()?;
        let root_tree = resolve_tree(&repo, rev)?;
        let clean = path.trim_matches('/');
        let entry = root_tree
            .lookup_entry_by_path(clean)
            .map_err(|e| GitError::Gix(e.to_string()))?
            .ok_or_else(|| GitError::NotFound(format!("{rev}:{clean}")))?;
        self.read_blob(&repo, entry.object_id())
    }

    /// Line-by-line blame via `git blame --porcelain`.
    pub fn blame(&self, path: &str, rev: &str) -> Result<Vec<BlameLine>> {
        crate::find::check(path)?;
        let rev_arg = if rev.is_empty() { "HEAD" } else { rev };
        validate_name(rev_arg, "revision")?;
        let out = self.git_read(["--literal-pathspecs", "blame", "--porcelain", rev_arg, "--", path])?;
        Ok(parse_blame_porcelain(&out.stdout))
    }
}

fn resolve_tree<'a>(repo: &'a gix::Repository, rev: &str) -> Result<gix::Tree<'a>> {
    let id = repo.rev_parse_single(rev).map_err(|e| GitError::NotFound(format!("{rev}: {e}")))?.detach();
    let obj = repo.find_object(id).map_err(|e| GitError::Gix(e.to_string()))?;
    obj.peel_to_tree().map_err(|e| GitError::Gix(e.to_string()))
}

type Labels = HashMap<ObjectId, Vec<String>>;

fn resolve_log_tips(repo: &gix::Repository, opts: &LogOptions, labels: &Labels) -> Result<Vec<ObjectId>> {
    if opts.all {
        let mut tips: Vec<_> = labels.keys().copied().collect();
        tips.sort_unstable();
        return Ok(tips);
    }

    if !opts.from.is_empty() {
        let mut tips = Vec::with_capacity(opts.from.len());
        for rev in &opts.from {
            validate_name(rev, "revision")?;
            let id =
                repo.rev_parse_single(rev.as_str()).map_err(|e| GitError::NotFound(format!("{rev}: {e}")))?.detach();
            tips.push(id);
        }
        return Ok(tips);
    }

    match repo.head_id() {
        Ok(id) => Ok(vec![id.detach()]),
        Err(_) => Ok(Vec::new()),
    }
}

/// Whether history shows what this points at. Stashes have a tab of their own.
fn is_shown(name: &str) -> bool {
    ["refs/heads/", "refs/remotes/", "refs/tags/"].iter().any(|prefix| name.starts_with(prefix))
}

pub(crate) fn collect_ref_labels(repo: &gix::Repository) -> Labels {
    log_refs(repo, &[]).map(|(labels, _)| labels).unwrap_or_default()
}

fn is_hidden(full: &str, short: &str, hidden: &HashSet<&str>) -> bool {
    hidden.contains(full) || (!short.starts_with("refs/") && hidden.contains(short))
}

fn log_refs(repo: &gix::Repository, hidden: &[String]) -> Result<(Labels, HashSet<ObjectId>)> {
    let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let mut map = Labels::new();
    let mut protected = HashSet::new();
    if let Ok(head) = repo.head_id() {
        protected.insert(head.detach());
        map.entry(head.detach()).or_default().push("HEAD".into());
    }
    let platform = repo.references().map_err(|e| GitError::Gix(e.to_string()))?;
    let iter = platform.all().map_err(|e| GitError::Gix(e.to_string()))?;
    for r in iter.flatten() {
        let full = r.name().as_bstr().to_string();
        let short = r.name().shorten().to_string();
        if !is_shown(&full) || is_hidden(&full, &short, &hidden) {
            continue;
        }
        let remote_head = full.starts_with("refs/remotes/") && full.ends_with("/HEAD");
        let leads_to = r.target().try_name().map(|name| (name.as_bstr().to_string(), name.shorten().to_string()));
        if remote_head && leads_to.is_some_and(|(t_full, t_short)| is_hidden(&t_full, &t_short, &hidden)) {
            continue;
        }
        let Ok(id) = r.into_fully_peeled_id() else { continue };
        let id = id.detach();
        // A tag can point at a file, and any ref at something that is gone.
        if repo.find_commit(id).is_err() {
            continue;
        }
        if remote_head || matches!(full.as_str(), "refs/heads/main" | "refs/heads/master") {
            protected.insert(id);
        }
        let labels = map.entry(id).or_default();
        if !remote_head {
            labels.push(short);
        }
    }
    Ok((map, protected))
}

const UNKNOWN_GEN: u32 = u32::MAX;
/// Commits that git's commit-graph file doesn't have, so they are read one by one.
const MOST_UNCACHED: usize = 5_000;
const SATURATED_GEN: u32 = 0x3fff_ffff;

/// Lazily scans ancestors in topological order so closed merges suppress side tips regardless of committer dates.
struct CollapseScanner {
    open: HashSet<ObjectId>,
    uncached_done: bool,
    uncached_roots: Vec<ObjectId>,
    heap: BinaryHeap<(u32, ObjectId)>,
    seen: HashSet<ObjectId>,
    required: HashSet<ObjectId>,
}

impl CollapseScanner {
    fn new(open: HashSet<ObjectId>, tips: &[(ObjectId, u32, bool)]) -> Self {
        let mut uncached_roots = Vec::new();
        let mut heap = BinaryHeap::new();
        let mut required = HashSet::new();
        for &(id, level, req) in tips {
            if req {
                required.insert(id);
            }
            if level == UNKNOWN_GEN {
                uncached_roots.push(id);
            } else {
                heap.push((level, id));
            }
        }
        Self { open, uncached_done: false, uncached_roots, heap, seen: HashSet::new(), required }
    }

    fn advance_past(
        &mut self,
        target_gen: u32,
        optional: &mut HashSet<ObjectId>,
        read: &impl Fn(ObjectId) -> Result<(i64, u32, Vec<ObjectId>)>,
    ) -> Result<()> {
        if !self.uncached_done {
            self.uncached_done = true;
            self.scan_uncached(optional, read)?;
        }
        if target_gen == UNKNOWN_GEN {
            return Ok(());
        }
        while self.heap.peek().is_some_and(|&(g, _)| g > target_gen) {
            let (_, id) = self.heap.pop().unwrap();
            if !self.seen.insert(id) || (!self.required.contains(&id) && !optional.contains(&id)) {
                continue;
            }
            let (_, _, parents) = read(id)?;
            let expand = parents.len() > 1 && self.open.contains(&id);
            for (i, parent) in parents.into_iter().enumerate() {
                if i > 0 && !expand {
                    optional.remove(&parent);
                } else {
                    self.required.insert(parent);
                    if !self.seen.contains(&parent) {
                        let (_, p_gen, _) = read(parent)?;
                        self.heap.push((p_gen, parent));
                    }
                }
            }
        }
        Ok(())
    }

    fn scan_uncached(
        &mut self,
        optional: &mut HashSet<ObjectId>,
        read: &impl Fn(ObjectId) -> Result<(i64, u32, Vec<ObjectId>)>,
    ) -> Result<()> {
        if self.uncached_roots.is_empty() {
            return Ok(());
        }
        let mut nodes: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
        let mut boundary_gen: HashMap<ObjectId, u32> = HashMap::new();
        // The newest first, and only so many: what is left out is decided by the dates alone.
        let mut heap = BinaryHeap::new();
        for id in std::mem::take(&mut self.uncached_roots) {
            heap.push((read(id)?.0, id));
        }
        while let Some((_, id)) = heap.pop().filter(|_| nodes.len() < MOST_UNCACHED) {
            if nodes.contains_key(&id) {
                continue;
            }
            let (_, _, parents) = read(id)?;
            let expand = parents.len() > 1 && self.open.contains(&id);
            for (i, &p) in parents.iter().enumerate() {
                if i > 0 && !expand {
                    continue;
                }
                if !nodes.contains_key(&p) && !boundary_gen.contains_key(&p) {
                    let (time, p_gen, _) = read(p)?;
                    if p_gen == UNKNOWN_GEN {
                        heap.push((time, p));
                    } else {
                        boundary_gen.insert(p, p_gen);
                    }
                }
            }
            nodes.insert(id, parents);
        }

        let mut in_deg: HashMap<ObjectId, usize> = nodes.keys().map(|&id| (id, 0)).collect();
        for parents in nodes.values() {
            for p in parents {
                if let Some(deg) = in_deg.get_mut(p) {
                    *deg += 1;
                }
            }
        }

        let mut ready: Vec<ObjectId> = in_deg.iter().filter(|&(_, &d)| d == 0).map(|(&id, _)| id).collect();
        while let Some(id) = ready.pop() {
            let parents = &nodes[&id];
            let active = self.required.contains(&id) || optional.contains(&id);
            let expand = parents.len() > 1 && self.open.contains(&id);
            for (i, &p) in parents.iter().enumerate() {
                if active {
                    if i > 0 && !expand {
                        optional.remove(&p);
                    } else {
                        self.required.insert(p);
                        if let Some(&p_gen) = boundary_gen.get(&p) {
                            self.heap.push((p_gen, p));
                        }
                    }
                }
                if let Some(deg) = in_deg.get_mut(&p) {
                    *deg -= 1;
                    if *deg == 0 {
                        ready.push(p);
                    }
                }
            }
        }
        Ok(())
    }
}

fn filtered_walk<'a>(
    repo: &'a gix::Repository,
    tips: Vec<ObjectId>,
    protected: HashSet<ObjectId>,
    opts: &'a LogOptions,
) -> Result<impl Iterator<Item = Result<ObjectId>> + 'a> {
    let graph = repo.commit_graph_if_enabled().ok().flatten();
    let shallow = repo.shallow_commits().map_err(|e| GitError::Gix(e.to_string()))?;
    let open: Option<HashSet<ObjectId>> = opts
        .collapse
        .as_ref()
        .filter(|_| !opts.first_parent)
        .map(|ids| ids.iter().filter_map(|s| ObjectId::from_hex(s.as_bytes()).ok()).collect());
    let read = move |id: ObjectId| -> Result<(i64, u32, Vec<ObjectId>)> {
        if let Some(graph) = &graph
            && let Some(commit) = graph.commit_by_id(id)
        {
            let time = commit.committer_timestamp() as i64;
            let g = commit.generation();
            let level = if g > 0 && g < SATURATED_GEN { g } else { UNKNOWN_GEN };
            let parents = commit
                .iter_parents()
                .map(|pos| pos.map(|p| graph.id_at(p).to_owned()))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| GitError::Gix(e.to_string()))?;
            return Ok((time, level, parents));
        }
        let commit = repo.find_commit(id).map_err(|e| GitError::Gix(e.to_string()))?;
        let time = commit.time().map_err(|e| GitError::Gix(e.to_string()))?.seconds;
        let parents = if shallow.as_ref().is_some_and(|ids| ids.binary_search(&id).is_ok()) {
            Vec::new()
        } else {
            commit.parent_ids().map(|p| p.detach()).collect()
        };
        Ok((time, UNKNOWN_GEN, parents))
    };
    let mut queue = BinaryHeap::new();
    let mut optional = HashSet::new();
    let mut initial_tips = Vec::new();
    for id in tips {
        let required = open.is_none() || protected.contains(&id);
        let (time, level, parents) = read(id)?;
        if !required {
            optional.insert(id);
        }
        if open.is_some() {
            initial_tips.push((id, level, required));
        }
        queue.push((time, required, id, level, parents));
    }
    let mut scanner: Option<CollapseScanner> = None;
    let mut seen = HashSet::new();
    Ok(std::iter::from_fn(move || {
        loop {
            let (_, required, id, level, parents) = queue.pop()?;
            if !required {
                if let Some(open) = &open {
                    let s = scanner.get_or_insert_with(|| CollapseScanner::new(open.clone(), &initial_tips));
                    if let Err(e) = s.advance_past(level, &mut optional, &read) {
                        return Some(Err(e));
                    }
                }
                if !optional.contains(&id) {
                    continue;
                }
            }
            if !seen.insert(id) {
                continue;
            }
            let expand = parents.len() > 1 && open.as_ref().is_some_and(|ids| ids.contains(&id));
            for (i, parent) in parents.into_iter().enumerate() {
                if i > 0 && !expand {
                    optional.remove(&parent);
                } else if !seen.contains(&parent) {
                    match read(parent) {
                        Ok((time, p_gen, p_parents)) => queue.push((time, true, parent, p_gen, p_parents)),
                        Err(e) => return Some(Err(e)),
                    }
                }
            }
            return Some(Ok(id));
        }
    }))
}

fn build_commit(commit: &gix::Commit<'_>, ref_map: &HashMap<ObjectId, Vec<String>>) -> Result<Commit> {
    let id = commit.id;
    let parents = commit.parent_ids().map(|p| p.detach().to_string()).collect();
    let author_sig = commit.author().map_err(|e| GitError::Gix(e.to_string()))?;
    let author = String::from_utf8_lossy(author_sig.name.as_ref()).into_owned();
    let email = String::from_utf8_lossy(author_sig.email.as_ref()).into_owned();
    let time = author_sig.seconds();

    let raw_msg = commit.message_raw().map_err(|e| GitError::Gix(e.to_string()))?;
    let msg_str = String::from_utf8_lossy(raw_msg.as_ref());
    let (subject, body) = split_commit_message(&msg_str);
    let refs = ref_map.get(&id).cloned().unwrap_or_default();

    Ok(Commit { oid: id.to_string(), parents, author, email, time, subject, body, refs })
}

pub(crate) fn split_commit_message(msg: &str) -> (String, String) {
    let trimmed = msg.trim_end_matches('\n');
    match trimmed.split_once('\n') {
        Some((first, rest)) => (first.trim_end_matches('\r').to_owned(), rest.trim_start_matches('\n').to_owned()),
        None => (trimmed.trim_end_matches('\r').to_owned(), String::new()),
    }
}

fn matches_search(commit: &Commit, query_lower: &str) -> bool {
    commit.subject.to_lowercase().contains(query_lower)
        || commit.body.to_lowercase().contains(query_lower)
        || commit.author.to_lowercase().contains(query_lower)
        || commit.email.to_lowercase().contains(query_lower)
        || commit.oid.starts_with(query_lower)
}

fn commit_touches_path(repo: &gix::Repository, commit: &gix::Commit<'_>, path: &str) -> bool {
    let clean = path.trim_matches('/');
    let Ok(tree) = commit.tree() else {
        return false;
    };
    let cur = tree.lookup_entry_by_path(clean).ok().flatten().map(|e| e.object_id());

    let parents: Vec<ObjectId> = commit.parent_ids().map(|p| p.detach()).collect();
    if parents.is_empty() {
        return cur.is_some();
    }

    for parent_id in parents {
        let parent_entry = repo
            .find_commit(parent_id)
            .ok()
            .and_then(|c| c.tree().ok())
            .and_then(|t| t.lookup_entry_by_path(clean).ok().flatten())
            .map(|e| e.object_id());
        if parent_entry != cur {
            return true;
        }
    }
    false
}

pub(crate) fn parse_blame_porcelain(output: &[u8]) -> Vec<BlameLine> {
    let mut meta: HashMap<String, (String, i64, String)> = HashMap::new();
    let mut lines = Vec::new();
    let mut cur_oid = String::new();
    let mut cur_line = 0usize;
    let mut cur_author = String::new();
    let mut cur_time = 0i64;

    let mut subject = String::new();
    for raw in String::from_utf8_lossy(output).lines() {
        if let Some(content) = raw.strip_prefix('\t') {
            if !cur_author.is_empty() {
                meta.insert(cur_oid.clone(), (cur_author.clone(), cur_time, subject.clone()));
            }
            let (author, time, subject) = meta.get(&cur_oid).cloned().unwrap_or_default();
            lines.push(BlameLine {
                subject,
                committed: cur_oid.bytes().any(|b| b != b'0'),
                oid: cur_oid.clone(),
                author,
                time,
                line: cur_line,
                text: content.to_owned(),
            });
            continue;
        }

        if let Some(a) = raw.strip_prefix("author ") {
            cur_author = a.to_owned();
        } else if let Some(s) = raw.strip_prefix("summary ") {
            subject = s.to_owned();
        } else if let Some(t) = raw.strip_prefix("author-time ") {
            cur_time = t.parse().unwrap_or(0);
        } else {
            let mut parts = raw.split_whitespace();
            if let (Some(oid), Some(_orig), Some(final_line)) = (parts.next(), parts.next(), parts.next())
                && matches!(oid.len(), 40 | 64)
                && oid.bytes().all(|b| b.is_ascii_hexdigit())
                && let Ok(num) = final_line.parse::<usize>()
            {
                cur_oid = oid.to_owned();
                cur_line = num;
                cur_author.clear();
                subject.clear();
                cur_time = 0;
            }
        }
    }
    lines
}
