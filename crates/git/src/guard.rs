//! Ignored files are in no commit and no snapshot, and git replaces them without a word. Every command that changes the
//! working copy asks here first, before anything moves.

use crate::{GitError, Repo, Result};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

impl Repo {
    /// Refuses if there are any, and names the first.
    pub(crate) fn none_in_the_way(&self, files: Vec<String>) -> Result<()> {
        let [first, rest @ ..] = &files[..] else { return Ok(()) };
        let more = if rest.is_empty() { String::new() } else { format!(" and {} more", rest.len()) };
        Err(GitError::InvalidInput(format!(
            "{first}{more} would be overwritten, and git doesn't know this file. Move it first."
        )))
    }

    /// Before the files of `to` are checked out.
    pub(crate) fn can_check_out(&self, to: &str) -> Result<()> {
        let files = match self.head()?.oid {
            Some(now) => self.in_the_way(&now, to)?,
            None => {
                let all = self.git_read(["ls-tree", "-r", "-z", "--name-only", "--full-tree", to])?.stdout_string();
                self.untracked_among(all.split('\0'))?
            }
        };
        self.none_in_the_way(files)
    }

    /// Before a hard reset, which also brings back what was only taken out of the index.
    pub(crate) fn can_reset(&self, to: &str) -> Result<()> {
        self.can_check_out(to)?;
        let all = self.git_read(["ls-tree", "-r", "-z", "--name-only", "--full-tree", to])?.stdout_string();
        self.none_in_the_way(self.untracked_among(all.split('\0'))?)?;
        self.none_in_the_way(self.replaced_on_disk()?)
    }

    /// Before `theirs` is merged.
    pub(crate) fn can_merge(&self, theirs: &str) -> Result<()> {
        // Without an answer, for example from an old git, every file that is new there counts.
        let to = self.merged_tree(None, theirs)?;
        self.can_check_out(to.as_deref().unwrap_or(theirs))
    }

    /// Before these commits are applied to what is checked out, or taken back.
    pub(crate) fn can_apply(&self, oids: &[&str], backwards: bool) -> Result<()> {
        if let [oid] = oids {
            let parent = format!("{oid}^");
            let (base, theirs) = if backwards { (*oid, &parent[..]) } else { (&parent[..], *oid) };
            if let Some(tree) = self.merged_tree(Some(base), theirs)? {
                return self.can_check_out(&tree);
            }
        }
        // Each one builds on the one before, so whatever they write counts.
        let filter = if backwards { "--diff-filter=DMT" } else { "--diff-filter=AMT" };
        let mut written = String::new();
        for oid in oids {
            let args =
                ["diff-tree", "-r", "-z", "--root", "--no-commit-id", "--name-only", "--no-renames", filter, oid];
            written.push_str(&self.git_read(args)?.stdout_string());
        }
        self.none_in_the_way(self.untracked_among(written.split('\0'))?)
    }

    /// Before the commits after `onto` are applied to it, one after the other. Without it, all of them.
    pub(crate) fn can_rebase(&self, onto: Option<&str>) -> Result<()> {
        let mut files = match onto {
            Some(onto) => self.in_the_way("HEAD", onto)?,
            None => Vec::new(),
        };
        files.extend(self.in_the_way_of(&onto.map_or("HEAD".into(), |onto| format!("{onto}..HEAD")))?);
        let mut seen = HashSet::new();
        files.retain(|file| seen.insert(file.clone()));
        self.none_in_the_way(files)
    }

    /// The files that a merge into HEAD leaves on disk, conflicts too. None if git can't tell.
    fn merged_tree(&self, base: Option<&str>, theirs: &str) -> Result<Option<String>> {
        let base = base.map(|base| format!("--merge-base={base}"));
        let mut args = vec!["merge-tree", "--write-tree", "--name-only", "--no-messages"];
        args.extend(base.as_deref());
        args.extend(["HEAD", theirs]);
        let out = self.git_write_raw(args)?;
        // 1 is a conflict.
        let told = matches!(out.status.code(), Some(0 | 1));
        let tree = out.stdout_string().lines().next().unwrap_or_default().to_owned();
        Ok((told && tree.len() >= 40 && tree.bytes().all(|b| b.is_ascii_hexdigit())).then_some(tree))
    }

    /// Files on disk that git doesn't track, ignored ones too, where `to` has a file. Git replaces ignored ones
    /// without a word, and no snapshot has them.
    pub(crate) fn in_the_way(&self, now: &str, to: &str) -> Result<Vec<String>> {
        let args = ["diff-tree", "-r", "-z", "--raw", "--no-renames", "--diff-filter=AT", now, to, "--"];
        self.replaced_by(&self.git_read(args)?.stdout_string())
    }

    /// The same for commits that are checked out one after the other: whatever one of them adds or removes.
    pub(crate) fn in_the_way_of(&self, range: &str) -> Result<Vec<String>> {
        self.in_the_way_of_changes(range, "--diff-filter=ADT")
    }

    pub(crate) fn in_the_way_of_changes(&self, range: &str, filter: &str) -> Result<Vec<String>> {
        let args = ["log", "--no-show-signature", "--format=", "--raw", "-z", "-m", "--no-renames"];
        let args = args.into_iter().chain(["--root", filter, range, "--"]);
        self.replaced_by(&self.git_read(args)?.stdout_string())
    }

    /// Files that git doesn't track by now, and that putting the index and the files to `to` would replace.
    pub(crate) fn replaced_from_index(&self, to: &str) -> Result<Vec<String>> {
        let args = ["diff-index", "--cached", "-R", "--raw", "-z", "--no-renames", "--diff-filter=AT", to, "--"];
        self.replaced_by(&self.git_read(args)?.stdout_string())
    }

    /// The same, but only ignored files. The others are in every snapshot.
    pub(crate) fn ignored_from_index(&self, to: &str) -> Result<Vec<String>> {
        let args = ["diff-index", "--cached", "-R", "--raw", "-z", "--no-renames", "--diff-filter=AT", to, "--"];
        let raw = self.git_read(args)?.stdout_string();
        let saved = self.git_read(["ls-files", "-z", "--others", "--exclude-standard"])?.stdout_string();
        self.replaced_except(&raw, &saved)
    }

    /// Files that git doesn't track and that stand where a file from the index was, as a folder or below it. Bringing
    /// that file back replaces them.
    pub(crate) fn replaced_on_disk(&self) -> Result<Vec<String>> {
        let gone = self.git_read(["diff-files", "--raw", "-z", "--no-renames"])?.stdout_string();
        let mut fields = gone.split('\0');
        let mut paths = Vec::new();
        while let (Some(about), Some(path)) = (fields.next(), fields.next()) {
            if !about.starts_with(":160000") {
                paths.push(path);
            }
        }
        self.unknown_among(paths.into_iter(), "", true)
    }

    /// The same for bringing back the files of `to`. Only ignored ones, since the others are in every snapshot.
    pub(crate) fn ignored_on_disk(&self, to: &str) -> Result<Vec<String>> {
        let tree = self.git_read(["ls-tree", "-r", "-z", "--full-tree", to])?.stdout_string();
        // Git leaves the folder of a submodule alone, but not a file where one above it has to be.
        let file_above = |path: &str| {
            let mut above = path.match_indices('/').map(|(i, _)| &path[..i]);
            above.find(|a| fs::symlink_metadata(self.path().join(a)).is_ok_and(|m| !m.is_dir())).map(str::to_owned)
        };
        let paths = tree.split('\0').filter_map(|entry| entry.split_once('\t'));
        let files: Vec<String> = paths
            .filter_map(|(about, path)| match about.starts_with("160000") {
                true => file_above(path),
                false => Some(path.to_owned()),
            })
            .collect();
        let saved = self.git_read(["ls-files", "-z", "--others", "--exclude-standard"])?.stdout_string();
        self.unknown_among(files.iter().map(String::as_str), &saved, true)
    }

    /// The same for bringing the changes of a stash back.
    pub(crate) fn replaced_by_stash(&self, stash: &str) -> Result<Vec<String>> {
        let args = ["diff-tree", "-r", "-z", "--raw", "--no-renames", "--diff-filter=AMT"];
        let before = format!("{stash}^1");
        self.replaced_by(&self.git_read(args.into_iter().chain([&before[..], stash, "--"]))?.stdout_string())
    }

    /// What the changes of git's `--raw -z` would replace.
    pub(crate) fn replaced_by(&self, raw: &str) -> Result<Vec<String>> {
        self.replaced_except(raw, "")
    }

    /// `saved` are files that may be replaced, each with a NUL behind it.
    fn replaced_except(&self, raw: &str, saved: &str) -> Result<Vec<String>> {
        let mut fields = raw.split('\0');
        let (mut paths, mut found) = (Vec::new(), Vec::new());
        while let Some(about) = fields.next() {
            let Some(about) = about.trim_start_matches('\n').strip_prefix(':') else { continue };
            let Some(path) = fields.next() else { break };
            let mut modes = about.split(' ').map(|mode| mode == "160000");
            let (was_submodule, submodule) = (modes.next() == Some(true), modes.next() == Some(true));
            let folder = fs::symlink_metadata(self.path().join(path)).is_ok_and(|m| m.is_dir());
            match about.ends_with('T') {
                // Everything in the submodule's folder goes when a file takes its place.
                true if was_submodule && folder => found.extend(first_unknown(self.path(), path, &|_| false)?),
                true => {}
                // Git leaves the folder of a submodule alone, on the way out and back in.
                false if (submodule || was_submodule) && folder => {}
                false => paths.push(path),
            }
        }
        found.extend(self.unknown_among(paths.into_iter(), saved, false)?);
        Ok(found)
    }

    /// Files on disk that git doesn't track, ignored ones too, and that writing these paths would replace: the file
    /// itself, a file where a folder has to be, or files in a folder where a file has to be.
    pub(crate) fn untracked_among<'a>(&self, paths: impl Iterator<Item = &'a str>) -> Result<Vec<String>> {
        self.unknown_among(paths, "", false)
    }

    /// With `tracked_too`, a path that git knows counts as well, because something else may be on disk there.
    fn unknown_among<'a>(
        &self,
        paths: impl Iterator<Item = &'a str>,
        saved: &str,
        tracked_too: bool,
    ) -> Result<Vec<String>> {
        let mut paths = paths.filter(|p| !p.is_empty()).peekable();
        if paths.peek().is_none() {
            return Ok(Vec::new());
        }
        // Where `Foo` and `foo` are one file, git may know it by the other name.
        let one = self.git_read_raw(["config", "--type=bool", "core.ignorecase"])?.stdout_string().trim() == "true";
        let name = |path: &str| if one { path.to_lowercase() } else { path.to_owned() };
        let tracked = self.git_read(["ls-files", "-z"])?.stdout_string();
        let exact: HashSet<&str> = tracked.split('\0').collect();
        let tracked: HashSet<String> = tracked.split('\0').chain(saved.split('\0')).map(name).collect();
        let known = |path: &str| tracked.contains(&name(path));

        let mut folders: HashMap<&str, bool> = HashMap::new();
        let mut found = Vec::new();
        for path in paths.filter(|p| tracked_too || !exact.contains(p)) {
            let mut below_a_file = false;
            for above in path.match_indices('/').map(|(i, _)| &path[..i]) {
                let folder = *folders
                    .entry(above)
                    .or_insert_with(|| !fs::symlink_metadata(self.path().join(above)).is_ok_and(|m| !m.is_dir()));
                if !folder {
                    below_a_file = true;
                    if !known(above) {
                        found.push(above.to_owned());
                    }
                    break;
                }
            }
            let Some(there) = fs::symlink_metadata(self.path().join(path)).ok().filter(|_| !below_a_file) else {
                continue;
            };
            if there.is_dir() {
                found.extend(first_unknown(self.path(), path, &known)?);
            } else if !known(path) {
                found.push(path.to_owned());
            }
        }
        let mut seen = HashSet::new();
        found.retain(|path| seen.insert(path.clone()));
        Ok(found)
    }
}

/// A file below this folder that git doesn't know. What Finder leaves everywhere doesn't count.
fn first_unknown(root: &Path, folder: &str, known: &dyn Fn(&str) -> bool) -> Result<Option<String>> {
    for entry in fs::read_dir(root.join(folder))? {
        let entry = entry?;
        let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            if let Some(found) = first_unknown(root, &path, known)? {
                return Ok(Some(found));
            }
        } else if entry.file_name() != ".DS_Store" && !known(&path) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}
