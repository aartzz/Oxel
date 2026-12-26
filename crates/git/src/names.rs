//! Which branch a name means. Git takes `topic` for a tag before a branch, and `heads/topic` for the branch `topic`
//! even if there is one that is called `heads/topic`.

use crate::run::validate_name;
use crate::{Repo, Result};

/// `topic` of `refs/heads/topic`, `origin/topic` of `refs/remotes/origin/topic`. Only for words, never for git.
pub(crate) fn plain(name: &str) -> &str {
    name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/remotes/")).unwrap_or(name)
}

impl Repo {
    /// The short name for a full one, because git writes it into messages and conflicts. The full one if git would
    /// take the short one for something else. Anything that isn't a full name stays as it is.
    pub(crate) fn exact(&self, name: &str) -> Result<String> {
        validate_name(name, "branch or revision")?;
        let short = plain(name);
        if short == name || short.starts_with('-') {
            return Ok(name.to_owned());
        }
        let means = self.git_read_raw(["rev-parse", "-q", "--verify", "--symbolic-full-name", short])?;
        Ok(if means.stdout_string().trim() == name { short } else { name }.to_owned())
    }

    /// The full name for one that somebody wrote or chose, if it is a branch here or of a remote.
    pub(crate) fn branch_first(&self, name: &str) -> Result<String> {
        validate_name(name, "branch or revision")?;
        for full in [format!("refs/heads/{name}"), format!("refs/remotes/{name}")] {
            if self.git_read_raw(["show-ref", "--verify", "--quiet", &full])?.status.success() {
                return Ok(full);
            }
        }
        Ok(name.to_owned())
    }

    pub(crate) fn commit_named(&self, name: &str) -> Result<String> {
        let commit = format!("{name}^{{commit}}");
        Ok(self.git_read(["rev-parse", "-q", "--verify", &commit])?.stdout_string().trim().to_owned())
    }
}
