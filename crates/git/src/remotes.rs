//! Looking after remotes: names, addresses, taking one away and back, and fetching without asking anybody.

use crate::remote::{Progress, parse_github_url};
use crate::run::{run_git, validate_name};
use crate::{GitError, Repo, Result};
use std::collections::BTreeMap;
use std::ffi::OsString;

/// What went away with a remote, or with pruning one, to bring it back.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemovedRemote {
    pub name: String,
    /// Keys and values of git's settings: the remote's own, and the upstreams of branches.
    config: Vec<(String, String)>,
    /// Remote branches, and the commit or the other ref that each pointed at.
    refs: BTreeMap<String, String>,
}

impl RemovedRemote {
    /// The remote branches that went, without the remote's name.
    pub fn branches(&self) -> Vec<&str> {
        let start = format!("refs/remotes/{}/", self.name);
        self.refs.keys().filter_map(|r| r.strip_prefix(&start)).filter(|b| *b != "HEAD").collect()
    }

    /// The local branches that followed one of them.
    pub fn followers(&self) -> Vec<&str> {
        self.config.iter().filter_map(|(k, _)| k.strip_prefix("branch.")?.strip_suffix(".remote")).collect()
    }
}

/// What fetching in the background came to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuietFetch {
    pub fetched: Vec<String>,
    /// Remotes that want a password, or whose program for ssh could ask for one.
    pub needs_you: Vec<String>,
    /// Remotes that couldn't be reached, and why.
    pub failed: Vec<(String, String)>,
}

/// An address that git reads as one, and not as an option or a program to start (`ext::…`).
pub(crate) fn validate_address(url: &str) -> Result<()> {
    validate_name(url, "address")?;
    if url.contains(['\n', '\r']) || url.contains("::") && !url.contains("://[") && !url.starts_with(['/', '.']) {
        return Err(GitError::InvalidInput(format!("this isn't an address: {url}")));
    }
    Ok(())
}

/// The same repository on GitHub, over ssh instead of https or the other way around.
pub fn other_protocol(url: &str) -> Option<String> {
    let repo = parse_github_url(url)?;
    let web = url.trim().starts_with("http");
    Some(if web { format!("git@github.com:{repo}.git") } else { format!("https://github.com/{repo}.git") })
}

impl Repo {
    pub fn add_remote(&self, name: &str, url: &str) -> Result<()> {
        validate_name(name, "remote")?;
        validate_address(url)?;
        self.git_write(["remote", "add", "--", name, url]).map(drop)
    }

    /// Changes where a remote is fetched from. Pushing goes there too, unless it has an address of its own.
    pub fn set_remote_url(&self, name: &str, url: &str) -> Result<()> {
        validate_name(name, "remote")?;
        validate_address(url)?;
        self.git_write(["remote", "set-url", "--", name, url]).map(drop)
    }

    /// Gives pushing an address of its own. `None` pushes to where fetching reads from.
    pub fn set_push_url(&self, name: &str, url: Option<&str>) -> Result<()> {
        validate_name(name, "remote")?;
        if !self.remotes()?.iter().any(|r| r.name == name) {
            return Err(GitError::NotFound(format!("remote '{name}'")));
        }
        let key = format!("remote.{name}.pushurl");
        if let Some(url) = url {
            validate_address(url)?;
            return self.git_write(["config", "--local", "--replace-all", &key, url]).map(drop);
        }
        if self.local_config()?.iter().any(|(k, _)| *k == key) {
            self.git_write(["config", "--local", "--unset-all", &key])?;
        }
        Ok(())
    }

    /// Renames a remote together with its branches here and what follows them.
    pub fn rename_remote(&self, old: &str, new: &str) -> Result<()> {
        validate_name(old, "remote")?;
        validate_name(new, "remote")?;
        self.git_write(["remote", "rename", "--", old, new]).map(drop)
    }

    /// Takes a remote away, with its branches here. Nothing changes on the server.
    pub fn remove_remote(&self, name: &str) -> Result<RemovedRemote> {
        validate_name(name, "remote")?;
        let config = self.local_config()?;
        let follows: Vec<String> = config
            .iter()
            .filter(|(k, v)| v == name && k.starts_with("branch.") && k.ends_with(".remote"))
            .map(|(k, _)| k.trim_end_matches("remote").to_owned())
            .collect();
        let goes = |key: &str, value: &str| {
            is_of(key, name)
                || follows.iter().any(|b| key.strip_prefix(b.as_str()).is_some_and(|k| k == "remote" || k == "merge"))
                || value == name && key.starts_with("branch.") && key.ends_with(".pushremote")
                || value == name && key == "remote.pushdefault"
        };
        let config = config.into_iter().filter(|(k, v)| goes(k, v)).collect();
        let before = self.remote_refs(name)?;
        self.git_write(["remote", "remove", "--", name])?;
        let left = self.remote_refs(name)?;
        let refs = before.into_iter().filter(|(r, _)| !left.contains_key(r)).collect();
        Ok(RemovedRemote { name: name.to_owned(), config, refs })
    }

    /// Asks the server which branches are gone there, without changing anything here.
    pub fn gone_branches(&self, remote: &str) -> Result<Vec<String>> {
        validate_name(remote, "remote")?;
        let out = self.git_write(["remote", "prune", "--dry-run", "--", remote])?.stdout_string();
        let start = format!("{remote}/");
        let names = out.lines().filter_map(|l| l.split_once("[would prune] ")).map(|(_, name)| name.trim());
        Ok(names.map(|n| n.strip_prefix(&start).unwrap_or(n).to_owned()).collect())
    }

    /// Forgets the branches of a remote that are gone on the server. Local branches stay.
    pub fn prune_remote(&self, remote: &str) -> Result<RemovedRemote> {
        validate_name(remote, "remote")?;
        let before = self.remote_refs(remote)?;
        self.git_write(["remote", "prune", "--", remote])?;
        let left = self.remote_refs(remote)?;
        let refs = before.into_iter().filter(|(r, _)| !left.contains_key(r)).collect();
        Ok(RemovedRemote { name: remote.to_owned(), config: vec![], refs })
    }

    /// Undoes `remove_remote` and `prune_remote`. What was set anew since then stays as it is.
    pub fn restore_remote(&self, removed: &RemovedRemote) -> Result<()> {
        let now = self.local_config()?;
        let own = |config: &[(String, String)]| config.iter().any(|(k, _)| is_of(k, &removed.name));
        if own(&now) && own(&removed.config) {
            return Err(GitError::UndoBlocked(format!("there is a remote '{}' again", removed.name)));
        }
        for (key, value) in &removed.config {
            // Both of a branch's lines or none of them, or it would follow something that never was.
            let section = key.rsplit_once('.').map_or(key.as_str(), |(section, _)| section);
            let follows = [format!("{section}.remote"), format!("{section}.merge")];
            let upstream = key.starts_with("branch.") && follows.contains(key);
            let taken = now.iter().any(|(k, _)| k == key || upstream && follows.contains(k));
            if !taken {
                self.git_write(["config", "--local", "--add", key, value])?;
            }
        }
        let present = self.remote_refs(&removed.name)?;
        for (name, target) in removed.refs.iter().filter(|(name, _)| !present.contains_key(*name)) {
            // A commit that git has cleared away since comes back with the next fetch.
            let _ = match target.starts_with("refs/") {
                true => self.git_write(["symbolic-ref", name, target]),
                false => self.git_write(["update-ref", name, target, ""]),
            };
        }
        Ok(())
    }

    pub fn fetch_all(&self, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        self.git_write_progress(["fetch", "--progress", "--all"], progress).map(drop)
    }

    /// Fetches from every remote without ever asking for something. It only moves branches of remotes:
    /// a remote that is set up to write elsewhere is left out.
    pub fn fetch_quietly(&self) -> Result<QuietFetch> {
        let config = self.local_config()?;
        let mut done = QuietFetch::default();
        let ssh = self.quiet_ssh()?;
        for remote in self.remotes()? {
            let name = remote.name;
            let specs = format!("remote.{name}.fetch");
            let skip = format!("remote.{name}.skipfetchall");
            let mut specs = config.iter().filter(|(k, _)| *k == specs).map(|(_, v)| v.as_str()).peekable();
            let elsewhere = |spec: &str| {
                let to = spec.split_once(':').map_or("", |(_, to)| to);
                !spec.starts_with('^') && !to.starts_with("refs/remotes/")
            };
            let skipped = config.iter().any(|(k, v)| *k == skip && matches!(v.as_str(), "true" | "yes" | "on" | "1"));
            if name.starts_with('-') || skipped || specs.peek().is_none() || specs.any(elsewhere) {
                continue;
            }
            let over_ssh = remote.url.starts_with("ssh://") || !remote.url.contains("://") && remote.url.contains(':');
            if over_ssh && ssh.is_none() {
                done.needs_you.push(name);
                continue;
            }
            // Empty means that no program may ask in git's place.
            let mut env: Vec<(&str, OsString)> = vec![
                ("GIT_ASKPASS", "".into()),
                ("SSH_ASKPASS_REQUIRE", "never".into()),
                ("GCM_INTERACTIVE", "never".into()),
            ];
            env.extend(ssh.clone().map(|ssh| ("GIT_SSH_COMMAND", ssh.into())));
            let args = [
                "-c",
                "credential.interactive=false",
                "-c",
                "http.lowSpeedLimit=100",
                "-c",
                "http.lowSpeedTime=30",
                "fetch",
                "--quiet",
                "--no-write-fetch-head",
                "--no-auto-maintenance",
                "--no-recurse-submodules",
                "--",
                &name,
            ];
            match run_git(self.path(), args, None, &env, false, true) {
                Ok(_) => done.fetched.push(name),
                Err(GitError::NoGit) => return Err(GitError::NoGit),
                Err(GitError::Auth(_)) => done.needs_you.push(name),
                Err(e) if wants_somebody(&e.to_string()) => done.needs_you.push(name),
                Err(e) => done.failed.push((name, crate::without_passwords(&e.to_string()))),
            }
        }
        Ok(done)
    }

    /// The command for ssh that fails instead of asking. `None` if another program is set, which might ask.
    fn quiet_ssh(&self) -> Result<Option<String>> {
        let set = std::env::var("GIT_SSH_COMMAND").ok().filter(|s| !s.trim().is_empty());
        let set = match set {
            Some(set) => Some(set),
            None => {
                let out = self.git_read_raw(["config", "--get", "core.sshCommand"])?.stdout_string();
                Some(out.trim().to_owned()).filter(|s| !s.is_empty())
            }
        };
        if set.is_none() && std::env::var_os("GIT_SSH").is_some() {
            return Ok(None);
        }
        let ssh = set.unwrap_or_else(|| "ssh".into());
        let program = ssh.split_whitespace().next().unwrap_or_default();
        let known = program.rsplit('/').next() == Some("ssh");
        Ok(known.then(|| format!("{ssh} -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=15")))
    }

    /// This repository's own settings. Git writes the first and last part of a key in small letters.
    pub(crate) fn local_config(&self) -> Result<Vec<(String, String)>> {
        let out = self.git_read(["config", "--local", "--list", "-z"])?.stdout_string();
        let entries = out.split('\0').filter(|e| !e.is_empty());
        Ok(entries
            .map(|e| e.split_once('\n').unwrap_or((e, "true")))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect())
    }

    fn remote_refs(&self, remote: &str) -> Result<BTreeMap<String, String>> {
        let under = format!("refs/remotes/{remote}/");
        let format = "--format=%(refname)%09%(objectname)%09%(symref)";
        let out = self.git_read(["for-each-ref", format, &under])?.stdout_string();
        let line = |line: &str| {
            let mut parts = line.split('\t');
            let (name, oid, other) = (parts.next()?, parts.next()?, parts.next().unwrap_or_default());
            Some((name.to_owned(), if other.is_empty() { oid } else { other }.to_owned()))
        };
        Ok(out.lines().filter_map(line).collect())
    }
}

/// Whether a key belongs to this remote, and not to `origin.old` when asked about `origin`.
fn is_of(key: &str, remote: &str) -> bool {
    let rest = key.strip_prefix("remote.").and_then(|k| k.strip_prefix(remote)).and_then(|k| k.strip_prefix('.'));
    rest.is_some_and(|rest| !rest.contains('.'))
}

/// Whether git gave up because nobody was there to answer.
fn wants_somebody(error: &str) -> bool {
    let error = error.to_lowercase();
    let signs = [
        "terminal prompts disabled",
        "unable to get password",
        "could not read password",
        "permission denied",
        "host key verification failed",
    ];
    signs.iter().any(|sign| error.contains(sign))
}
