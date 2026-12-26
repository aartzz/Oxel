//! Pulling is fetching, then merging or rebasing, as `git pull` does it. The two are apart here, because only after
//! fetching it is known which files would be replaced.

use crate::{Progress, Repo, Result};
use std::fs;

const NO: [&str; 5] = ["false", "no", "off", "0", ""];

impl Repo {
    /// Without `rebase` it does what git's own settings say, and merges if they say nothing.
    pub fn pull(&self, rebase: bool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let branch = self.head()?.branch.unwrap_or_default();
        let way = match rebase {
            true => Some("true".into()),
            false => self.pull_setting(&format!("branch.{branch}.rebase"))?.or(self.pull_setting("pull.rebase")?),
        };
        self.pull_with(way.as_deref().filter(|way| !NO.contains(way)), false, progress)
    }

    pub fn pull_ff_only(&self, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        self.pull_with(None, true, progress)
    }

    fn pull_with(&self, rebase: Option<&str>, only_forward: bool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
        let before = self.current_branch_oid();
        self.git_write_progress(["fetch", "--progress"], progress)?;
        // Read once: another fetch may write it anew at any time.
        let fetched = fs::read_to_string(self.git_dir().join("FETCH_HEAD")).unwrap_or_default();
        let theirs: Vec<&str> = fetched.lines().filter(|l| !l.contains("\tnot-for-merge\t")).collect();
        let oids: Vec<&str> = theirs.iter().filter_map(|line| line.split('\t').next()).collect();
        let (&[oid], Some((_, now))) = (&oids[..], &before) else {
            // No branch, nothing to pull from, several at once, or no commit yet. Git says what is wrong or does it.
            oids.iter().try_for_each(|oid| self.can_check_out(oid))?;
            let how = match rebase {
                _ if only_forward => "--ff-only",
                Some(_) => "--rebase",
                None => "--no-rebase",
            };
            self.git_write_progress(["pull", "--progress", how], progress)?;
            self.record_branch_move("pull", before);
            return Ok(());
        };
        let env = [("GIT_REFLOG_ACTION", "pull".into())];
        let mut others = Vec::new();
        let forward = self.git_read_raw(["merge-base", "--is-ancestor", now, oid])?.status.success();
        if let Some(way) = rebase.filter(|_| !forward) {
            self.can_rebase(Some(oid))?;
            others = self.may_move_along()?;
            let mut args = vec!["rebase"];
            if matches!(way, "merges" | "m") {
                args.push("--rebase-merges");
            }
            // Leaves out what the remote's branch had once and dropped since.
            match self.git_read_raw(["rev-parse", "--verify", "-q", "@{upstream}"])?.status.success() {
                true => args.extend(["--fork-point", "--onto", oid, "@{upstream}"]),
                false => args.push(oid),
            }
            self.git_write_env(args, &env, None)?;
        } else {
            self.can_merge(oid)?;
            let message = self.git_write_env(["fmt-merge-msg"], &[], Some(theirs[0].as_bytes()))?.stdout_string();
            let ff = match self.pull_setting("pull.ff")?.or(self.pull_setting("merge.ff")?).as_deref() {
                _ if only_forward || rebase.is_some() => Some("--ff-only"),
                Some("only") => Some("--ff-only"),
                Some(no) if NO.contains(&no) => Some("--no-ff"),
                Some(_) => Some("--ff"),
                None => None,
            };
            let mut args = vec!["merge", "--no-edit"];
            let kept = rebase.is_some() && self.pull_setting("rebase.autostash")?.is_some_and(|on| !NO.contains(&&*on));
            if kept {
                args.push("--autostash");
            }
            if !forward || ff == Some("--no-ff") {
                args.extend(["-m", message.trim_end()]);
            }
            args.extend(ff);
            args.push(oid);
            self.git_write_env(args, &env, None)?;
        }
        self.record_rebase("pull", before, others);
        if self.pull_setting("submodule.recurse")?.is_some_and(|on| !NO.contains(&&*on)) {
            let how = if rebase.is_some() { "--rebase" } else { "--checkout" };
            self.git_write(["submodule", "update", "--recursive", how])?;
        }
        Ok(())
    }

    /// What git's settings say, in all of its files.
    fn pull_setting(&self, key: &str) -> Result<Option<String>> {
        let found = self.git_read_raw(["config", "--get", key])?;
        Ok(found.status.success().then(|| found.stdout_string().trim().to_lowercase()))
    }
}
