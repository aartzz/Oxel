//! Keep the user's branches out of the rebase todo, even in other worktrees.
use crate::{GitError, RebaseAction, RebaseStep, Repo, Result, WorktreeFrom, run::validate_name};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub oid: String,
    pub count: usize,
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StackPush {
    remote: String,
    destination: String,
    // Remote name, lease and private branch.
    refs: Vec<(String, String, String)>,
}
fn changed() -> GitError {
    GitError::Changed("Stack changed. Fetch and check the branches again.".into())
}
impl Repo {
    fn stack_text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.git_read(args)?.stdout).trim_end().to_owned())
    }
    pub fn stack_choices(&self, base: &str) -> Result<Vec<Layer>> {
        validate_name(base, "base")?;
        let root = self.commit_named(base)?;
        let mut candidates = vec![];
        for b in self
            .branches()?
            .into_iter()
            .filter(|b| b.remote.is_none() && !b.name.starts_with("oxel-stack/") && b.oid != root)
        {
            if self.contains_commit(&root, &b.oid)? {
                let range = format!("{root}..{}", b.oid);
                let list = self.stack_text(&["rev-list", "--reverse", "--topo-order", &range])?;
                if let Some(first) = list.lines().next() {
                    let title = self
                        .stack_text(&["show", "-s", "--format=%B", first])?
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    candidates.push(Layer { name: b.name, oid: b.oid, count: list.lines().count(), title });
                }
            }
        }
        candidates.sort_by_key(|l| l.count);
        let mut choices: Vec<Layer> = vec![];
        'outer: for c in candidates {
            for prior in &choices {
                if prior.oid != c.oid && self.contains_commit(&prior.oid, &c.oid)? {
                    continue 'outer;
                }
            }
            choices.push(c)
        }
        Ok(choices)
    }
    pub fn push_layer(&self, remote: &str, repo: &str, layer: &Layer) -> Result<()> {
        validate_name(remote, "remote")?;
        if !self.remotes()?.iter().any(|r| {
            r.name == remote
                && (r.github.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(repo))
                    || (Path::new(repo).is_absolute() && r.url == repo))
        }) {
            return Err(changed());
        }
        let target = format!("refs/heads/{}", layer.name);
        self.git_read(["check-ref-format", &target])?;
        if self.stack_text(&["remote", "get-url", "--push", "--all", remote])?
            != self.stack_text(&["remote", "get-url", remote])?
            || self.commit_named(&target)? != layer.oid
        {
            return Err(changed());
        }
        self.git_write(["push", "--no-follow-tags", "--set-upstream", remote, &format!("{target}:{target}")])?;
        Ok(())
    }
    fn stack_heads(&self, repo: &str, names: &[String]) -> Result<(String, Vec<String>)> {
        let remote = self.pull_remote(repo)?.ok_or_else(changed)?;
        let mut heads = vec![];
        for name in names {
            let tracking = self.fetch_side(&remote, name)?;
            heads.push(self.commit_named(&tracking)?);
        }
        Ok((remote, heads))
    }
    pub fn stack_stale(&self, repo: &str, names: &[String]) -> Result<bool> {
        let (_, heads) = self.stack_heads(repo, names)?;
        for pair in heads.windows(2) {
            if !self.contains_commit(&pair[0], &pair[1])? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn rebase_stack(&self, repo: &str, base: &str, names: &[String], path: &Path) -> Result<()> {
        if names.len() < 2
            || names.iter().any(|n| n == base)
            || names.iter().collect::<std::collections::HashSet<_>>().len() != names.len()
        {
            return Err(changed());
        }
        let (remote, heads) = self.stack_heads(repo, names)?;
        let onto = self.commit_named(&self.fetch_side(&remote, base)?)?;
        if !heads.windows(2).any(|p| matches!(self.contains_commit(&p[0], &p[1]), Ok(false))) {
            return Err(changed());
        }
        let mut previous = onto.clone();
        let mut steps = vec![];
        let mut along = vec![];
        let mut refs = vec![];
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        for (i, (name, oid)) in names.iter().zip(&heads).enumerate() {
            if let Some(local) = self.local_branch_oid(name)
                && !self.contains_commit(&local, oid)?
            {
                return Err(GitError::Changed(format!("{name} has local commits outside the remote branch.")));
            }
            // A rewritten lower tip may still be in the tracking reflog. Don't replay it as part of the next layer.
            let mut start = previous.clone();
            if i > 0 && !self.contains_commit(&previous, oid)? {
                let lower = format!("refs/remotes/{remote}/{}", names[i - 1]);
                let fork = self.git_read_raw(["merge-base", "--fork-point", &lower, oid])?;
                if fork.status.success() {
                    start = fork.stdout_string().trim().to_owned();
                } else {
                    self.git_read(["merge-base", &previous, oid])?;
                }
            }
            let range = format!("{start}..{oid}");
            if !self.stack_text(&["rev-list", "--merges", &range])?.is_empty() {
                return Err(GitError::InvalidInput(format!("{name} contains merge commits.")));
            }
            let commits = self.stack_text(&["rev-list", "--reverse", &range])?;
            if commits.is_empty() {
                return Err(changed());
            }
            for commit in commits.lines() {
                steps.push(RebaseStep {
                    oid: commit.into(),
                    action: RebaseAction::Pick,
                    subject: String::new(),
                    body: String::new(),
                });
            }
            let private = format!("oxel-stack/{id}/{i}");
            refs.push((name.clone(), oid.clone(), private.clone()));
            along.push((private, oid.clone()));
            previous = oid.clone();
        }
        let (top, _) = along.pop().ok_or_else(changed)?;
        let destination = self.stack_text(&["remote", "get-url", "--push", "--all", &remote])?;
        if destination.lines().count() != 1 || destination != self.stack_text(&["remote", "get-url", &remote])? {
            return Err(changed());
        }
        let mut made_branches: Vec<&str> = Vec::with_capacity(refs.len());
        let mut made_worktree = false;
        let setup = (|| -> Result<Self> {
            for (_, oid, private) in &refs {
                self.git_write(["branch", "--no-track", private, oid])?;
                made_branches.push(private);
            }
            self.add_worktree(path, &WorktreeFrom::Branch(top))?;
            made_worktree = true;
            Self::open(path)
        })();
        let tree = match setup {
            Ok(tree) => tree,
            Err(err) => {
                if made_worktree {
                    let _ = self.remove_worktree(path, false);
                }
                for private in made_branches {
                    let _ = self.delete_branch(private, true);
                }
                return Err(err);
            }
        };
        let note = StackPush { remote, destination: repo.into(), refs };
        let before = tree.current_branch_oid();
        let result = tree.rebase_with(Some(&onto), &steps, Some(&along));
        if result.is_err() && tree.operation()?.is_none() {
            // It never began, so nothing in there is anyone's work.
            let _ = self.remove_worktree(path, false);
            for (_, _, private) in &note.refs {
                let _ = self.delete_branch(private, true);
            }
            return result;
        }
        tree.record_rebase("rebase stack", before, along);
        crate::run::atomic_write(
            &tree.git_dir().join("oxel-stack.json"),
            &serde_json::to_vec(&note).map_err(|_| changed())?,
        )?;
        Ok(())
    }
    pub fn pending_stack(&self) -> Option<StackPush> {
        let note: StackPush = serde_json::from_slice(&fs::read(self.git_dir().join("oxel-stack.json")).ok()?).ok()?;
        if self.operation().ok()?.is_some() || self.current_branch_oid()?.0 != note.refs.last()?.2 {
            return None;
        }
        let mut prev: Option<String> = None;
        for (_, _, branch) in &note.refs {
            let tip = self.local_branch_oid(branch)?;
            if let Some(ref lower) = prev
                && !self.contains_commit(lower, &tip).ok()?
            {
                return None;
            }
            prev = Some(tip);
        }
        Some(note)
    }
    pub fn push_stack(&self) -> Result<()> {
        let note = self.pending_stack().ok_or_else(changed)?;
        validate_name(&note.remote, "remote")?;
        if self.pull_remote(&note.destination)?.as_ref() != Some(&note.remote)
            || self.stack_text(&["remote", "get-url", "--push", "--all", &note.remote])?
                != self.stack_text(&["remote", "get-url", &note.remote])?
        {
            return Err(changed());
        }
        let mut args = vec!["push".to_owned(), "--atomic".into(), "--no-follow-tags".into()];
        let mut specs = vec![];
        for (name, lease, private) in note.refs {
            self.git_read(["check-ref-format", &format!("refs/heads/{name}")])?;
            if !private.starts_with("oxel-stack/")
                || !matches!(lease.len(), 40 | 64)
                || !lease.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(changed());
            }
            let tip = self.local_branch_oid(&private).ok_or_else(changed)?;
            if tip != lease {
                args.push(format!("--force-with-lease=refs/heads/{name}:{lease}"));
                specs.push(format!("{tip}:refs/heads/{name}"));
            }
        }
        if specs.is_empty() {
            return Err(changed());
        }
        args.push(note.remote);
        args.extend(specs);
        self.git_write(args).map_err(|e| {
            if e.to_string().contains("stale info") {
                GitError::Changed("Someone pushed meanwhile. Nothing was pushed.".into())
            } else {
                e
            }
        })?;
        fs::remove_file(self.git_dir().join("oxel-stack.json"))?;
        Ok(())
    }
}
