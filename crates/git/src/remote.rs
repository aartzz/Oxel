use crate::run::validate_name;
use crate::{GitError, Head, Repo, Result};
use std::ffi::OsString;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    /// Where it's fetched from. It may hold a password: show it through `without_passwords`.
    pub url: String,
    /// Where it's pushed to, if that is another address.
    pub push_url: Option<String>,
    pub github: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub phase: String,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct PushOptions {
    pub remote: String,
    pub branch: String,
    pub set_upstream: bool,
    pub force_with_lease: bool,
}

/// Extracts `"owner/name"` from GitHub HTTPS, SSH, git@, or git:// URLs.
pub fn parse_github_url(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let path = if let Some(rest) = trimmed.strip_prefix("git@github.com:") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let after_at = rest.split_once('@').map(|(_, h)| h).unwrap_or(rest);
        let (host, p) = after_at.split_once('/')?;
        let host_only = host.split(':').next().unwrap_or(host);
        if !host_only.eq_ignore_ascii_case("github.com") {
            return None;
        }
        p
    } else {
        let rest = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .or_else(|| trimmed.strip_prefix("git://"))?;
        let after_at = rest.split_once('@').map(|(_, h)| h).unwrap_or(rest);
        let (host, p) = after_at.split_once('/')?;
        let host_only = host.split(':').next().unwrap_or(host);
        if !host_only.eq_ignore_ascii_case("github.com") {
            return None;
        }
        p
    };

    let clean = path.trim_start_matches('/').trim_end_matches('/');
    let clean = clean.strip_suffix(".git").unwrap_or(clean);
    let mut parts = clean.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

/// Before the first commit HEAD names a branch that isn't there yet.
fn on(branch: &str) -> impl Fn(&Head) -> bool {
    move |head| head.branch.as_deref() == Some(branch) && head.oid.is_some()
}

impl Repo {
    /// Lists configured remotes using `gix`.
    pub fn remotes(&self) -> Result<Vec<Remote>> {
        let repo = self.open_gix()?;
        let mut out = Vec::new();
        for name_cow in repo.remote_names() {
            let name = name_cow.to_string();
            let config = repo.config_snapshot();
            let key = format!("remote.{name}.url");
            let url = config.string(&key).map(|s| s.to_string()).unwrap_or_default();
            let github = parse_github_url(&url);
            let push_url = config.string(&format!("remote.{name}.pushurl")).map(|s| s.to_string());
            out.push(Remote { name, url, push_url: push_url.filter(|p| !p.is_empty()), github });
        }
        Ok(out)
    }

    pub fn fetch(&self, remote: &str, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        validate_name(remote, "remote")?;
        self.git_write_progress(["fetch", "--progress", remote], progress)?;
        Ok(())
    }

    /// Pushes a branch. Force pushes always use `--force-with-lease=<ref>:<expected>`.
    pub fn push(&self, opts: &PushOptions, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        validate_name(&opts.remote, "remote")?;
        validate_name(&opts.branch, "branch")?;
        if !self.git_read_raw(["check-ref-format", "--branch", &opts.branch])?.status.success() {
            return Err(GitError::InvalidInput(format!("invalid branch name: {}", opts.branch)));
        }
        let mut args: Vec<OsString> = vec!["push".into(), "--progress".into()];
        if opts.set_upstream {
            args.push("-u".into());
        }
        if opts.force_with_lease {
            let expected = self.remote_tracking_oid(&opts.remote, &opts.branch).unwrap_or_default();
            args.push(OsString::from(format!("--force-with-lease=refs/heads/{}:{expected}", opts.branch)));
        }
        args.push(OsString::from(&opts.remote));
        // The whole name, because a tag or another branch could be meant by the short one.
        args.push(OsString::from(format!("refs/heads/{}", opts.branch)));
        match self.git_write_progress(args, progress) {
            Ok(_) => Ok(()),
            Err(GitError::Rejected(why)) if self.rewrote(&opts.remote, &opts.branch, &why) => {
                Err(GitError::Rewritten(why))
            }
            Err(e) => Err(e),
        }
    }

    /// The remote's own branch, as far as this clone knows.
    pub fn default_branch(&self, remote: &str) -> Option<String> {
        let name = format!("refs/remotes/{remote}/HEAD");
        let found = self.git_read_raw(["symbolic-ref", "-q", &name]).ok().filter(|o| o.status.success())?;
        found.stdout_string().trim().strip_prefix(&format!("refs/remotes/{remote}/")).map(str::to_owned)
    }

    /// Whether the remote's branch is one that was here before, so nobody else's work is on it.
    fn rewrote(&self, remote: &str, branch: &str, why: &str) -> bool {
        // "fetch first" means the remote has commits that were never seen here.
        if why.contains("fetch first") || why.contains("stale info") {
            return false;
        }
        let Some(theirs) = self.remote_tracking_oid(remote, branch) else { return false };
        let reflog = self.git_read(["reflog", "show", "--format=%H", &format!("refs/heads/{branch}")]);
        reflog.is_ok_and(|log| log.stdout_string().lines().any(|oid| oid == theirs))
    }

    /// Switches to a pull request. `head` is its branch when that is in the same repository, so that
    /// pushing works. Otherwise the commits go to a local branch `pr/<number>`.
    pub fn checkout_pull(&self, remote: &str, number: u64, head: Option<&str>) -> Result<String> {
        validate_name(remote, "remote")?;
        if let Some(head) = head {
            validate_name(head, "branch")?;
            let valid_branch = self.git_read_raw(["check-ref-format", "--branch", head])?.status.success();
            let tracking = format!("refs/remotes/{remote}/{head}");
            let is_symref = self.git_read_raw(["symbolic-ref", "-q", &tracking])?.status.success();
            // The branch may be gone after merging.
            if valid_branch && !is_symref {
                let spec = format!("+refs/heads/{head}:{tracking}");
                if self.git_write(["fetch", remote, &spec]).is_ok() {
                    self.switch_to_remote(remote, head)?;
                    return Ok(head.to_owned());
                }
            }
        }
        let pr_ref = format!("refs/pull/{number}/head");
        let branch = format!("pr/{number}");

        self.git_write(["fetch", remote, &pr_ref])?;
        let fetch_oid = self.git_read(["rev-parse", "FETCH_HEAD"])?.stdout_string().trim().to_owned();

        // Remembers what was fetched, to tell a force push from commits made here.
        let seen_ref = format!("refs/oxel/pulls/{number}");
        let seen = self.git_read_raw(["rev-parse", "--verify", "--quiet", &seen_ref])?.stdout_string();
        let existing = self.local_branch_oid(&branch);
        match existing {
            None => {
                self.can_check_out(&fetch_oid)?;
                self.check_out(&["switch", "-c", &branch, &fetch_oid], on(&branch))?;
            }
            Some(local_oid) => {
                let untouched = seen.trim() == local_oid
                    || self.git_read_raw(["merge-base", "--is-ancestor", &local_oid, &fetch_oid])?.status.success();
                self.can_check_out(if untouched { &fetch_oid } else { &local_oid })?;
                if untouched && local_oid != fetch_oid {
                    let on_branch = self.head()?.branch.as_deref() == Some(branch.as_str());
                    if on_branch {
                        self.check_move(&local_oid, &fetch_oid)?;
                        let before = Some((branch.clone(), local_oid));
                        self.keep_staged(|| self.git_write(["reset", "--keep", &fetch_oid]).map(|_| ()))?;
                        self.record_branch_move("checkout_pull", before);
                    } else {
                        self.git_write(["branch", "-f", &branch, &fetch_oid])?;
                        self.check_out(&["switch", &branch], on(&branch))?;
                    }
                } else {
                    self.check_out(&["switch", &branch], on(&branch))?;
                }
            }
        }
        self.git_write(["update-ref", &seen_ref, &fetch_oid])?;
        Ok(branch)
    }

    /// Switches to a branch of a remote: the local one if there is one, brought up to date if that
    /// loses nothing.
    pub fn switch_to_remote(&self, remote: &str, branch: &str) -> Result<()> {
        validate_name(remote, "remote")?;
        validate_name(branch, "branch")?;
        let theirs = format!("refs/remotes/{remote}/{branch}");
        let Some(local) = self.local_branch_oid(branch) else {
            self.can_check_out(&theirs)?;
            self.check_out(&["switch", "-c", branch, "--track", &theirs], on(branch))?;
            return Ok(());
        };
        let behind = self.git_read_raw(["merge-base", "--is-ancestor", &local, &theirs])?.status.success();
        self.can_check_out(&local)?;
        if behind {
            self.can_check_out(&theirs)?;
        }
        self.check_out(&["switch", branch], on(branch))?;
        if behind {
            let before = Some((branch.to_owned(), local));
            self.git_write(["merge", "--ff-only", &theirs])?;
            self.record_branch_move("update", before);
        }
        Ok(())
    }

    fn remote_tracking_oid(&self, remote: &str, branch: &str) -> Option<String> {
        let repo = self.open_gix().ok()?;
        let ref_name = format!("refs/remotes/{remote}/{branch}");
        let mut r = repo.find_reference(&ref_name).ok()?;
        Some(r.peel_to_id().ok()?.detach().to_string())
    }

    pub(crate) fn local_branch_oid(&self, branch: &str) -> Option<String> {
        let repo = self.open_gix().ok()?;
        let ref_name = format!("refs/heads/{branch}");
        let mut r = repo.find_reference(&ref_name).ok()?;
        Some(r.peel_to_id().ok()?.detach().to_string())
    }
}
