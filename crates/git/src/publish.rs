//! Putting a folder on a server for the first time, and moving a repository from one to another.

use std::{ffi::OsString, path::Path};

use crate::{
    GitError, Progress, Repo, Result,
    run::{run_git, run_git_progress, validate_name},
};

/// GitHub warns from 50 MB on, and refuses 100 MB.
pub const BIG: u64 = 50_000_000;

/// What a first commit would hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FirstCommit {
    /// Path and size, in the order git lists them.
    pub files: Vec<(String, u64)>,
    /// Folders that are repositories of their own. Git only saves a pointer to them.
    pub nested: Vec<String>,
}

impl FirstCommit {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }

    pub fn big(&self) -> impl Iterator<Item = &(String, u64)> {
        self.files.iter().filter(|(_, size)| *size > BIG)
    }

    /// Files that look like passwords or keys.
    pub fn secret(&self) -> impl Iterator<Item = &(String, u64)> {
        self.files.iter().filter(|(path, _)| looks_secret(path))
    }
}

/// Whether a file with this name usually holds something nobody else should see.
pub fn looks_secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let example = [".example", ".sample", ".template", ".dist", ".defaults"].iter().any(|end| name.ends_with(end));
    let env = name == ".env" || name.starts_with(".env.") || name.ends_with(".env");
    let key = [".pem", ".key", ".p12", ".pfx", ".p8", ".keystore", ".jks", ".ppk", ".mobileprovision"];
    let known = [
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        ".netrc",
        ".pgpass",
        ".htpasswd",
        "credentials.json",
        "secrets.json",
        "secrets.yml",
        "secrets.yaml",
        "secrets.toml",
    ];
    !example && (env || known.contains(&&*name) || key.iter().any(|end| name.ends_with(end)))
}

/// Whether git may copy from this address: only from a server, never from a path on this Mac or
/// through one of git's helpers, which could run a program.
pub fn is_server_address(url: &str) -> bool {
    let url = url.trim();
    if url.starts_with('-') || url.contains(char::is_whitespace) || url.contains("::") && !url.contains("://[") {
        return false;
    }
    let after = ["https://", "ssh://", "git://"].iter().find_map(|scheme| url.strip_prefix(scheme));
    if let Some(rest) = after {
        let host = rest.split('/').next().unwrap_or_default();
        return !host.is_empty() && !host.starts_with('-') && rest.len() > host.len() + 1;
    }
    // `git@host:path`, the short way to write ssh.
    let Some((host, path)) = url.split_once(':') else { return false };
    let user_and_host = host.split_once('@').is_some_and(|(user, host)| {
        let plain = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.contains('/');
        plain(user) && plain(host)
    });
    user_and_host && !path.is_empty() && !path.starts_with("//")
}

/// Takes names and passwords out of the addresses in a text, before anybody sees it.
pub fn without_passwords(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after.find(|c: char| c == '/' || c.is_whitespace() || "'\"".contains(c)).unwrap_or(after.len());
        rest = after[..end].rfind('@').map_or(after, |sign| &after[sign + 1..]);
    }
    out + rest
}

fn sized(root: &Path, listed: &str) -> FirstCommit {
    let mut found = FirstCommit::default();
    for path in listed.split('\0').filter(|p| !p.is_empty()) {
        match path.strip_suffix('/') {
            Some(folder) => found.nested.push(folder.into()),
            None => {
                let size = std::fs::symlink_metadata(root.join(path)).map_or(0, |m| m.len());
                found.files.push((path.into(), size));
            }
        }
    }
    found
}

/// What the first commit of a folder would hold. The folder stays as it is: git's own files go to
/// `scratch`, which is deleted afterwards.
pub fn look_at_folder(folder: &Path, scratch: &Path) -> Result<FirstCommit> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let git_dir = scratch.join(format!("look-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&git_dir);
    std::fs::create_dir_all(&git_dir)?;
    let listed = (|| {
        let args: [OsString; 4] = ["init".into(), "-q".into(), "--bare".into(), git_dir.clone().into()];
        run_git(scratch, args, None, &[], false, true)?;
        let args = ["-c", "core.bare=false", "ls-files", "-z", "--others", "--exclude-standard"];
        let env = [("GIT_DIR", git_dir.clone().into()), ("GIT_WORK_TREE", folder.into())];
        run_git(folder, args, None, &env, true, true)
    })();
    let _ = std::fs::remove_dir_all(&git_dir);
    Ok(sized(folder, &listed?.stdout_string()))
}

impl Repo {
    /// Makes a folder a repository, with `main` as its branch.
    pub fn init(folder: impl AsRef<Path>) -> Result<Self> {
        run_git(folder.as_ref(), ["init", "-q", "-b", "main"], None, &[], false, true)?;
        Self::open(folder)
    }

    /// What the first commit of a repository without one would hold.
    pub fn first_commit(&self) -> Result<FirstCommit> {
        let args = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate"];
        Ok(sized(self.path(), &self.git_read(args)?.stdout_string()))
    }

    /// Adds these files to `.gitignore`, so that they stay on this Mac.
    pub fn leave_out(&self, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        for path in paths {
            if path.contains(['\n', '\r', '\0']) {
                return Err(GitError::InvalidInput("Path cannot contain newlines or NUL bytes".into()));
            }
        }
        let file = self.path().join(".gitignore");
        if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.is_file()) {
            return Err(GitError::InvalidInput(".gitignore is not a regular file".into()));
        }
        let mut bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        for path in paths {
            // From the top of the folder, and without the signs that mean something there.
            let plain: String =
                path.chars().flat_map(|c| "*?[\\! #".contains(c).then_some('\\').into_iter().chain([c])).collect();
            bytes.extend_from_slice(format!("/{plain}\n").as_bytes());
        }
        Ok(crate::run::atomic_write(&file, &bytes)?)
    }

    /// Copies all branches and tags of a repository into `dir`, without its files. What GitHub keeps
    /// besides, such as `refs/pull`, stays behind: another repository would refuse it.
    pub fn copy_from(url: &str, dir: &Path, progress: &mut dyn FnMut(Progress)) -> Result<Self> {
        validate_name(url, "address")?;
        let parent = dir.parent().unwrap_or_else(|| Path::new("."));
        let args: Vec<OsString> =
            vec!["clone".into(), "--bare".into(), "--progress".into(), "--".into(), url.into(), dir.into()];
        run_git_progress(parent, args, progress)?;
        Self::open(dir)
    }

    /// Pushes all branches and tags. The branch in front goes first: the server makes the first one
    /// it gets the main one.
    pub fn push_all(&self, url: &str, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        validate_name(url, "address")?;
        let refs = self.git_read(["for-each-ref", "--count=1", "--format=%(refname)", "refs/heads", "refs/tags"])?;
        if refs.stdout_string().trim().is_empty() {
            return Err(GitError::InvalidInput("there is nothing in this repository yet".into()));
        }
        let head = self.git_read(["symbolic-ref", "-q", "HEAD"]).map(|o| o.stdout_string().trim().to_string());
        if let Ok(head) = head
            && self.git_read(["rev-parse", "-q", "--verify", &head]).is_ok()
        {
            self.git_write_progress(["push", "--progress", url, &format!("{head}:{head}")], progress)?;
        }
        let all = ["push", "--progress", url, "refs/heads/*:refs/heads/*", "refs/tags/*:refs/tags/*"];
        self.git_write_progress(all, progress).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_hold_secrets() {
        for path in [".env", "web/.env.local", "prod.env", "keys/server.pem", "id_ed25519", "a/credentials.json"] {
            assert!(looks_secret(path), "{path}");
        }
        for path in [".env.example", "env.rs", "src/key.rs", "id_ed25519.pub", ".envrc", "README.md"] {
            assert!(!looks_secret(path), "{path}");
        }
    }

    #[test]
    fn passwords_are_never_shown() {
        let text = "can't read 'https://ana:s3cret@host.dev/a.git' or ssh://git@host/b, but https://host/c@d";
        let shown = "can't read 'https://host.dev/a.git' or ssh://host/b, but https://host/c@d";
        assert_eq!(without_passwords(text), shown);
    }

    #[test]
    fn only_addresses_of_servers() {
        for url in [
            "https://gitlab.com/a/b.git",
            "ssh://git@host:22/a/b",
            "git://127.0.0.1/a",
            "git@codeberg.org:a/b.git",
            "https://[::1]/a",
        ] {
            assert!(is_server_address(url), "{url}");
        }
        for url in [
            "",
            "/Users/me/code",
            "file:///Users/me/code",
            "../code",
            "http://example.com/a",
            "ext::sh -c whoami",
            "ext::sh",
            "--upload-pack=x",
            "https://-oProxyCommand=x/a",
            "-oProxy@host:a",
            "git@-oProxyCommand=x:a",
            "host:path",
            "https://gitlab.com",
        ] {
            assert!(!is_server_address(url), "{url}");
        }
    }
}
