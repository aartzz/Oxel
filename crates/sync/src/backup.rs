//! Leaving the cache out of Time Machine. All of it but unsent text can be loaded again.

use std::path::Path;

use crate::Engine;

fn tmutil(args: &[&str], dir: &Path) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/tmutil").args(args).arg(dir).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Engine {
    /// Whether Time Machine leaves the cache out. `None` where there is no Time Machine. It asks a program, so
    /// not on the thread that draws.
    pub fn is_left_out_of_backups(&self) -> Option<bool> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        tmutil(&["isexcluded"], &self.inner.config.home).map(|said| said.contains("[Excluded]"))
    }

    pub fn leave_out_of_backups(&self, out: bool) -> bool {
        let verb = if out { "addexclusion" } else { "removeexclusion" };
        tmutil(&[verb], &self.inner.config.home).is_some()
    }
}
