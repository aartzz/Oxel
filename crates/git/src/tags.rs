//! Making tags, plain or signed, and pushing, deleting and bringing them back. Notes at a commit.

use crate::run::validate_name;
use crate::{GitError, Repo, Result, Tag};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTag {
    pub name: String,
    /// A commit, or anything that leads to one.
    pub at: String,
    /// Without one it is only a name for the commit.
    pub message: Option<String>,
    /// With the key that also signs commits.
    pub signed: bool,
}

/// A tag as a remote has it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTag {
    pub name: String,
    /// What the name points to, which is `Tag::object` if it is the same tag.
    pub object: String,
}

/// What somebody wrote about a commit afterwards, with `git notes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The list that it is in, usually `commits`.
    pub list: String,
    pub text: String,
}

impl Repo {
    pub fn new_tag(&self, tag: &NewTag) -> Result<()> {
        validate_name(&tag.name, "tag name")?;
        validate_name(&tag.at, "commit")?;
        let refuse = |why: &str| Err(GitError::InvalidInput(why.into()));
        let message = tag.message.as_deref().map(str::trim).filter(|m| !m.is_empty());
        if tag.signed && message.is_none() {
            return refuse("A signed tag needs a message.");
        }
        self.checked_tag_ref(&tag.name)?;
        if self.tag_object(&tag.name)?.is_some() {
            return Err(GitError::InvalidInput(format!("There is a tag {} already.", tag.name)));
        }
        // The setting tag.gpgSign would sign the others too.
        let mut args = vec!["tag", "--cleanup=whitespace", if tag.signed { "-s" } else { "--no-sign" }];
        if let Some(message) = message {
            args.extend(["-a", "-m", message]);
        }
        args.extend([tag.name.as_str(), tag.at.as_str()]);
        self.git_write(args).map(|_| ())
    }

    /// Pushes one tag and nothing else. Never replaces one that the remote has.
    pub fn push_tag(&self, remote: &str, name: &str) -> Result<()> {
        validate_name(name, "tag name")?;
        let tag = self.checked_tag_ref(name)?;
        self.push_only(remote, &[], &format!("{tag}:{tag}")).map_err(|err| match err {
            GitError::Rejected(_) => {
                GitError::InvalidInput(format!("{remote} has another tag {name} already. Nothing was pushed."))
            }
            err => err,
        })
    }

    /// Deletes a tag on the remote, only if it still is what the person saw.
    pub fn delete_remote_tag(&self, remote: &str, tag: &RemoteTag) -> Result<()> {
        validate_name(&tag.name, "tag name")?;
        validate_name(&tag.object, "tag object")?;
        let name = self.checked_tag_ref(&tag.name)?;
        let lease = format!("--force-with-lease={name}:{}", tag.object);
        self.push_only(remote, &[&lease], &format!(":{name}")).map_err(|err| match err {
            GitError::Rejected(_) => GitError::InvalidInput(format!(
                "The tag {} on {remote} is gone or was changed meanwhile. Nothing was deleted.",
                tag.name
            )),
            err => err,
        })
    }

    /// A push with one ref, whatever the settings add to a push.
    fn push_only(&self, remote: &str, options: &[&str], what: &str) -> Result<()> {
        validate_name(remote, "remote")?;
        let mut args = vec!["-c", "push.followTags=false", "push", "--recurse-submodules=no"];
        args.extend(options);
        args.extend([remote, what]);
        self.git_write(args).map(|_| ())
    }

    /// Asks the remote for its tags, over the network.
    pub fn remote_tags(&self, remote: &str) -> Result<Vec<RemoteTag>> {
        validate_name(remote, "remote")?;
        let said = self.git_read(["ls-remote", "--tags", "--refs", remote])?.stdout_string();
        let read = |line: &str| {
            let (object, name) = line.split_once('\t')?;
            Some(RemoteTag { name: name.strip_prefix("refs/tags/")?.to_owned(), object: object.to_owned() })
        };
        Ok(said.lines().filter_map(read).collect())
    }

    /// Deletes a tag here, only if it still is the one that the person saw.
    pub fn remove_tag(&self, tag: &Tag) -> Result<()> {
        validate_name(&tag.name, "tag name")?;
        validate_tag_oid(&tag.object)?;
        self.git_write(["update-ref", "-d", &tag_ref(&tag.name), &tag.object]).map(|_| ())
    }

    /// Brings a deleted tag back, if there is no new one with its name.
    pub fn restore_tag(&self, tag: &Tag) -> Result<()> {
        validate_name(&tag.name, "tag name")?;
        validate_tag_oid(&tag.object)?;
        if self.tag_object(&tag.name)?.is_some() {
            return Err(GitError::UndoBlocked(format!("There is a new tag {} meanwhile.", tag.name)));
        }
        let none = "0".repeat(tag.object.len());
        self.git_write(["update-ref", &tag_ref(&tag.name), &tag.object, &none]).map(|_| ())
    }

    /// A push would take `*` for every tag.
    fn checked_tag_ref(&self, name: &str) -> Result<String> {
        let full = tag_ref(name);
        if !self.git_read_raw(["check-ref-format", &full])?.status.success() {
            return Err(GitError::InvalidInput("Git doesn't take this name for a tag.".into()));
        }
        Ok(full)
    }

    fn tag_object(&self, name: &str) -> Result<Option<String>> {
        let out = self.git_read_raw(["rev-parse", "-q", "--verify", &tag_ref(name)])?;
        Ok(out.status.success().then(|| out.stdout_string().trim().to_owned()))
    }

    /// All notes at a commit, from every list that this clone has.
    pub fn notes(&self, oid: &str) -> Result<Vec<Note>> {
        validate_name(oid, "commit")?;
        let lists = self.git_read(["for-each-ref", "--format=%(refname)", "refs/notes/"])?.stdout_string();
        let mut notes = Vec::new();
        for full in lists.lines() {
            let out = self.git_read_raw(["notes", &format!("--ref={full}"), "show", oid])?;
            let text = out.stdout_string().trim_end().to_owned();
            if out.status.success() && !text.is_empty() {
                notes.push(Note { list: full.trim_start_matches("refs/notes/").to_owned(), text });
            }
        }
        Ok(notes)
    }
}

fn validate_tag_oid(oid: &str) -> Result<()> {
    if (oid.len() == 40 || oid.len() == 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(GitError::InvalidInput("invalid tag object id".into()))
    }
}

fn tag_ref(name: &str) -> String {
    format!("refs/tags/{name}")
}
