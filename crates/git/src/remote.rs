use crate::run::validate_name;
use crate::{GitError, Repo, Result};
use std::ffi::OsString;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub url: String,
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
            out.push(Remote { name, url, github });
        }
        Ok(out)
    }

    pub fn fetch(&self, remote: &str, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        validate_name(remote, "remote")?;
        self.git_write_progress(["fetch", "--progress", remote], progress)?;
        Ok(())
    }

    pub fn pull(&self, rebase: bool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let before = self.current_branch_oid();
        let mut args = vec!["pull", "--progress"];
        if rebase {
            args.push("--rebase");
        }
        self.git_write_progress(args, progress)?;
        self.record_branch_move("pull", before);
        Ok(())
    }

    pub fn pull_ff_only(&self, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let before = self.current_branch_oid();
        self.git_write_progress(["pull", "--progress", "--ff-only"], progress)?;
        self.record_branch_move("pull", before);
        Ok(())
    }

    /// Pushes a branch. Force pushes always use `--force-with-lease=<ref>:<expected>`.
    pub fn push(&self, opts: &PushOptions, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        validate_name(&opts.remote, "remote")?;
        validate_name(&opts.branch, "branch")?;
        let mut args: Vec<OsString> = vec!["push".into(), "--progress".into()];
        if opts.set_upstream {
            args.push("-u".into());
        }
        if opts.force_with_lease {
            let expected = self.remote_tracking_oid(&opts.remote, &opts.branch).unwrap_or_default();
            args.push(OsString::from(format!("--force-with-lease=refs/heads/{}:{expected}", opts.branch)));
        }
        args.push(OsString::from(&opts.remote));
        args.push(OsString::from(&opts.branch));
        self.git_write_progress(args, progress)?;
        Ok(())
    }

    /// Fetches `refs/pull/<number>/head` into local branch `pr/<number>` and switches to it.
    /// If `pr/<number>` already exists with no local commits ahead of the fetched PR head, updates it.
    pub fn checkout_pull(&self, remote: &str, number: u64) -> Result<String> {
        validate_name(remote, "remote")?;
        let pr_ref = format!("refs/pull/{number}/head");
        let branch = format!("pr/{number}");

        self.git_write(["fetch", remote, &pr_ref])?;
        let fetch_oid = self.git_read(["rev-parse", "FETCH_HEAD"])?.stdout_string().trim().to_owned();

        let existing = self.local_branch_oid(&branch);
        match existing {
            None => {
                self.git_write(["switch", "-c", &branch, &fetch_oid])?;
            }
            Some(local_oid) => {
                let is_ancestor =
                    self.git_read_raw(["merge-base", "--is-ancestor", &local_oid, &fetch_oid])?.status.success();
                if is_ancestor && local_oid != fetch_oid {
                    let on_branch = self.head()?.branch.as_deref() == Some(branch.as_str());
                    if on_branch {
                        let before = Some((branch.clone(), local_oid));
                        self.git_write(["merge", "--ff-only", &fetch_oid])?;
                        self.record_branch_move("checkout_pull", before);
                    } else {
                        self.git_write(["branch", "-f", &branch, &fetch_oid])?;
                        self.git_write(["switch", &branch])?;
                    }
                } else {
                    self.git_write(["switch", &branch])?;
                }
            }
        }
        Ok(branch)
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

#[allow(dead_code)]
fn _err_use(_: GitError) {}
