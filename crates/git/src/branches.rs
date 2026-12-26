use crate::history::split_commit_message;
use crate::run::validate_name;
use crate::status::{ahead_behind, resolve_upstream};
use crate::{GitError, Repo, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub remote: Option<String>,
    pub oid: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub is_head: bool,
    pub time: i64,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    /// The commit that it leads to.
    pub oid: String,
    /// What the name itself points to: an object with the message, or the commit.
    pub object: String,
    pub message: Option<String>,
    pub signed: bool,
    pub time: i64,
}

impl Repo {
    /// Lists local and remote-tracking branches using `gix`.
    pub fn branches(&self) -> Result<Vec<Branch>> {
        let repo = self.open_gix()?;
        let head_ref = repo.head().ok().and_then(|h| h.referent_name().map(|n| n.as_bstr().to_string()));

        let mut out = Vec::new();
        let platform = repo.references().map_err(|e| GitError::Gix(e.to_string()))?;

        if let Ok(iter) = platform.local_branches() {
            for mut r in iter.flatten() {
                let full_name = r.name().as_bstr().to_string();
                let name = r.name().shorten().to_string();
                let Ok(id) = r.peel_to_id() else {
                    continue;
                };
                let oid_obj = id.detach();
                let (time, subject) = commit_summary(&repo, oid_obj);
                let (upstream, ahead, behind) = match resolve_upstream(&repo, &name) {
                    Some((up_name, up_id)) => {
                        let (a, b) = ahead_behind(&repo, oid_obj, up_id);
                        (Some(up_name), a, b)
                    }
                    None => (None, 0, 0),
                };
                out.push(Branch {
                    name,
                    remote: None,
                    oid: oid_obj.to_string(),
                    upstream,
                    ahead,
                    behind,
                    is_head: head_ref.as_deref() == Some(full_name.as_str()),
                    time,
                    subject,
                });
            }
        }

        if let Ok(iter) = platform.remote_branches() {
            for mut r in iter.flatten() {
                let short = r.name().shorten().to_string();
                if short.ends_with("/HEAD") {
                    continue;
                }
                let Ok(id) = r.peel_to_id() else {
                    continue;
                };
                let oid_obj = id.detach();
                let (time, subject) = commit_summary(&repo, oid_obj);
                let (remote_name, branch_name) = match short.split_once('/') {
                    Some((rem, br)) => (Some(rem.to_owned()), br.to_owned()),
                    None => (None, short),
                };
                out.push(Branch {
                    name: branch_name,
                    remote: remote_name,
                    oid: oid_obj.to_string(),
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                    is_head: false,
                    time,
                    subject,
                });
            }
        }

        Ok(out)
    }

    pub fn create_branch(&self, name: &str, from: Option<&str>, switch: bool) -> Result<()> {
        validate_name(name, "branch name")?;
        if let Some(base) = from {
            validate_name(base, "start point")?;
        }
        if switch {
            let mut args = vec!["switch", "-c", name];
            if let Some(base) = from {
                self.can_check_out(base)?;
                args.push(base);
            }
            self.git_write(args)?;
        } else {
            let mut args = vec!["branch", name];
            if let Some(base) = from {
                args.push(base);
            }
            self.git_write(args)?;
        }
        Ok(())
    }

    pub fn switch(&self, name: &str) -> Result<()> {
        validate_name(name, "branch name")?;
        // Without a branch of this name, git makes one from a remote's.
        let local = format!("refs/heads/{name}");
        let found =
            self.git_read(["for-each-ref", "--format=%(refname)", &local, &format!("refs/remotes/*/{name}")])?;
        let found = found.stdout_string();
        match found.lines().find(|r| *r == local) {
            Some(local) => self.can_check_out(local)?,
            None => found.lines().try_for_each(|theirs| self.can_check_out(theirs))?,
        }
        self.git_write(["switch", name])?;
        Ok(())
    }

    pub fn switch_detached(&self, oid: &str) -> Result<()> {
        validate_name(oid, "commit oid")?;
        self.can_check_out(oid)?;
        self.git_write(["switch", "--detach", oid])?;
        Ok(())
    }

    pub fn rename_branch(&self, old: &str, new: &str) -> Result<()> {
        validate_name(old, "old branch name")?;
        validate_name(new, "new branch name")?;
        self.git_write(["branch", "-m", old, new])?;
        Ok(())
    }

    /// Follows a branch that got another name on the remote: fetches the new one, then renames the
    /// local branch and has it follow there. Without the new branch on the remote nothing changes.
    pub fn follow_rename(&self, remote: &str, old: &str, new: &str) -> Result<()> {
        let upstream = format!("{remote}/{new}");
        self.fetch(remote, &mut |_| {})?;
        self.git_read(["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{upstream}")])?;
        self.rename_branch(old, new)?;
        self.set_upstream(new, Some(&format!("refs/remotes/{upstream}")))?;
        // What `origin` alone stands for. Not every clone has it.
        let _ = self.git_write(["remote", "set-head", remote, new]);
        Ok(())
    }

    pub fn delete_branch(&self, name: &str, force: bool) -> Result<()> {
        validate_name(name, "branch name")?;
        let flag = if force { "-D" } else { "-d" };
        self.git_write(["branch", flag, name])?;
        Ok(())
    }

    /// Local branch names whose tip is already reachable from HEAD.
    pub fn merged_branches(&self) -> Result<std::collections::HashSet<String>> {
        if !self.has_head_commit() {
            return Ok(std::collections::HashSet::new());
        }
        let out = self.git_read(["branch", "--merged", "HEAD", "--format=%(refname:lstrip=2)"])?;
        Ok(out.stdout_string().lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect())
    }

    pub fn set_upstream(&self, branch: &str, upstream: Option<&str>) -> Result<()> {
        validate_name(branch, "branch name")?;
        match upstream {
            Some(up) => {
                validate_name(up, "upstream")?;
                let flag = format!("--set-upstream-to={up}");
                self.git_write(["branch", &flag, branch])?;
            }
            None => {
                self.git_write(["branch", "--unset-upstream", branch])?;
            }
        }
        Ok(())
    }

    /// Tags that contain a commit, the newest version first.
    pub fn tags_with(&self, oid: &str) -> Result<Vec<String>> {
        validate_name(oid, "commit oid")?;
        let out = self.git_read(["tag", "--sort=-version:refname", "--contains", oid])?;
        Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect())
    }

    /// Lists tags using `gix`, including annotated tag messages when present.
    pub fn tags(&self) -> Result<Vec<Tag>> {
        let repo = self.open_gix()?;
        let platform = repo.references().map_err(|e| GitError::Gix(e.to_string()))?;
        let mut out = Vec::new();
        if let Ok(iter) = platform.tags() {
            for mut r in iter.flatten() {
                let name = r.name().shorten().to_string();
                let Some(direct_id) = r.try_id() else {
                    continue;
                };
                let direct_oid = direct_id.detach();
                let Ok(obj) = repo.find_object(direct_oid) else {
                    continue;
                };
                if obj.kind == gix::object::Kind::Tag {
                    let tag = obj.into_tag();
                    let tag_ref = tag.decode().ok();
                    let text = tag_ref.as_ref().map(|t| String::from_utf8_lossy(t.message.as_ref()).into_owned());
                    // Gix only takes PGP signatures off the message.
                    let ssh = text.as_ref().and_then(|t| t.find("-----BEGIN SSH SIGNATURE-----"));
                    let signed = ssh.is_some() || tag_ref.as_ref().is_some_and(|t| t.signature.is_some());
                    let message = text.map(|t| t[..ssh.unwrap_or(t.len())].trim_end().to_owned());
                    let tagger_time = tag.tagger().ok().flatten().map(|sig| sig.seconds());
                    let oid = r.peel_to_id().ok().map(|id| id.detach()).unwrap_or(direct_oid);
                    let time = tagger_time.unwrap_or_else(|| commit_summary(&repo, oid).0);
                    let (oid, object) = (oid.to_string(), direct_oid.to_string());
                    out.push(Tag { name, oid, object, message, signed, time });
                } else {
                    let (time, _) = commit_summary(&repo, direct_oid);
                    let oid = direct_oid.to_string();
                    out.push(Tag { name, object: oid.clone(), oid, message: None, signed: false, time });
                }
            }
        }
        Ok(out)
    }

    pub fn create_tag(&self, name: &str, oid: &str, message: Option<&str>) -> Result<()> {
        validate_name(name, "tag name")?;
        validate_name(oid, "target oid")?;
        match message {
            Some(msg) => {
                self.git_write(["tag", "-a", name, "-m", msg, oid])?;
            }
            None => {
                self.git_write(["tag", name, oid])?;
            }
        }
        Ok(())
    }

    pub fn delete_tag(&self, name: &str) -> Result<()> {
        validate_name(name, "tag name")?;
        self.git_write(["tag", "-d", name])?;
        Ok(())
    }
}

fn commit_summary(repo: &gix::Repository, oid: gix::ObjectId) -> (i64, String) {
    let Ok(commit) = repo.find_commit(oid) else {
        return (0, String::new());
    };
    let time = commit.author().ok().map(|a| a.seconds()).unwrap_or(0);
    let subject = commit
        .message_raw()
        .ok()
        .map(|raw| split_commit_message(&String::from_utf8_lossy(raw.as_ref())).0)
        .unwrap_or_default();
    (time, subject)
}
