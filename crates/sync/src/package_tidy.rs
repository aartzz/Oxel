//! Tidying up: deleting versions of a container that have no tag, one per second.
//!
//! It only runs while Oxel does. Nothing of it is saved, so nothing goes on after a restart. A version
//! with a tag never goes: the list leaves it out, starting leaves it out again, and right before each
//! one is deleted GitHub is asked whether it got a tag meanwhile.

use std::{
    sync::PoisonError,
    time::{Duration, Instant},
};

use github::{
    ApiError, Client,
    packages::{PackageKind, PackageVersion},
};

use crate::{
    Engine, Inner,
    package_fate::{PackageFate, PackageOutcome, version_path},
    packages::PackageAt,
};

const PAUSE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Finished,
    Stopped,
    /// GitHub, or the connection, said no before this version was deleted.
    Refused(String),
    /// No answer came for the last one, so nobody knows whether it's gone.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tidying {
    pub at: PackageAt,
    pub total: usize,
    pub deleted: usize,
    /// They got a tag meanwhile, or were gone already.
    pub left_alone: usize,
    /// GitHub wouldn't delete these: the number of the version, and why.
    pub kept: Vec<(u64, String)>,
    pub stopping: bool,
    pub end: Option<End>,
}

/// GitHub said that it has no tag. If it said nothing about tags, that isn't enough.
fn is_untagged(version: &PackageVersion) -> bool {
    version.id != 0 && version.tags().is_some_and(<[String]>::is_empty)
}

/// The versions without a tag that `is_old` says are old enough.
pub fn untagged(
    kind: PackageKind,
    versions: &[PackageVersion],
    is_old: impl Fn(&PackageVersion) -> bool,
) -> Vec<PackageVersion> {
    if kind != PackageKind::Container {
        return vec![];
    }
    versions.iter().filter(|v| is_untagged(v) && is_old(v)).cloned().collect()
}

enum Step {
    Deleted,
    LeftAlone,
    Kept(String),
    End(End),
}

impl Engine {
    /// Starts deleting these. `false` if the account is tidying up already, or nothing may go.
    pub fn tidy_up(&self, account: u64, at: PackageAt, versions: &[PackageVersion]) -> bool {
        let ids: Vec<u64> = untagged(at.kind, versions, |_| true).iter().map(|v| v.id).collect();
        if ids.is_empty() {
            return false;
        }
        {
            let mut state = self.inner.state();
            if state.tidying.get(&account).is_some_and(|run| run.end.is_none()) {
                return false;
            }
            let run = Tidying {
                at: at.clone(),
                total: ids.len(),
                deleted: 0,
                left_alone: 0,
                kept: vec![],
                stopping: false,
                end: None,
            };
            state.tidying.insert(account, run);
        }
        self.spawn(move |inner| inner.tidy(account, &at, &ids));
        true
    }

    /// How far it is, or how it ended.
    pub fn tidying(&self, account: u64) -> Option<Tidying> {
        self.inner.state().tidying.get(&account).cloned()
    }

    /// Nothing more is sent after this, except what is on its way.
    pub fn stop_tidying(&self, account: u64) {
        if let Some(run) = self.inner.state().tidying.get_mut(&account) {
            run.stopping = true;
        }
        self.inner.wake.notify_all();
    }

    /// Forgets how it ended, once the person has seen it.
    pub fn forget_tidying(&self, account: u64) {
        let mut state = self.inner.state();
        if state.tidying.get(&account).is_some_and(|run| run.end.is_some()) {
            state.tidying.remove(&account);
        }
    }
}

impl Inner {
    fn tidy(&self, account: u64, at: &PackageAt, ids: &[u64]) {
        let mut end = End::Finished;
        for (i, id) in ids.iter().enumerate() {
            if i > 0 {
                self.pause_tidying(account);
            }
            let step = self.tidy_one(account, at, *id);
            if matches!(step, Step::Deleted) {
                let _ = self.package_changed(account, at, &PackageFate::Delete { version: Some(*id) });
            }
            let mut state = self.state();
            let Some(run) = state.tidying.get_mut(&account) else { return };
            match step {
                Step::Deleted => run.deleted += 1,
                Step::LeftAlone => run.left_alone += 1,
                Step::Kept(why) => run.kept.push((*id, why)),
                Step::End(why) => {
                    end = why;
                    break;
                }
            }
        }
        if let Some(run) = self.state().tidying.get_mut(&account) {
            run.end = Some(end);
        }
        self.ask_package(account, at);
    }

    fn tidy_one(&self, account: u64, at: &PackageAt, id: u64) -> Step {
        if self.tidying_stops(account) {
            return Step::End(End::Stopped);
        }
        let Some(client) = self.client(account) else {
            return Step::End(End::Refused(ApiError::SignedOut.to_string()));
        };
        match still_untagged(&client, at, id) {
            Ok(true) => {}
            Ok(false) => return Step::LeftAlone,
            Err(e) => return Step::End(End::Refused(e.to_string())),
        }
        // Stop may have been clicked while GitHub answered.
        if self.tidying_stops(account) {
            return Step::End(End::Stopped);
        }
        let path = version_path(at, id);
        match client.write(github::Method::DELETE, &path, None) {
            Ok(_) => Step::Deleted,
            // About this version only, such as too many downloads.
            Err(ApiError::Status { status: status @ (400 | 422), message }) => {
                Step::Kept(ApiError::Status { status, message }.to_string())
            }
            Err(e) => match e.into() {
                PackageOutcome::Refused(why) => Step::End(End::Refused(why)),
                PackageOutcome::Unknown | PackageOutcome::Done => Step::End(End::Unknown),
            },
        }
    }

    fn tidying_stops(&self, account: u64) -> bool {
        let state = self.state();
        state.stop || state.tidying.get(&account).is_none_or(|run| run.stopping)
    }

    fn pause_tidying(&self, account: u64) {
        let end = Instant::now() + PAUSE;
        while !self.tidying_stops(account) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let state = self.state();
            drop(
                self.wake
                    .wait_timeout(state, left.min(Duration::from_millis(100)))
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }
}

fn still_untagged(client: &Client, at: &PackageAt, id: u64) -> Result<bool, ApiError> {
    match client.get::<PackageVersion>(&version_path(at, id)) {
        Ok(version) => Ok(version.id == id && is_untagged(&version)),
        Err(ApiError::NotFound) => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use github::packages::{Tags, VersionMetadata};

    use super::*;

    fn version(id: u64, tags: Option<&[&str]>) -> PackageVersion {
        let container = tags.map(|tags| Tags { tags: tags.iter().map(ToString::to_string).collect() });
        let metadata = Some(VersionMetadata { package_type: Some(PackageKind::Container), container });
        PackageVersion { id, metadata, ..Default::default() }
    }

    #[test]
    fn a_version_with_a_tag_is_never_in_the_list() {
        let all = [
            version(1, Some(&["latest"])),
            version(2, Some(&[])),
            version(3, Some(&["", "v1"])),
            version(4, None),
            PackageVersion { id: 5, ..Default::default() },
            version(0, Some(&[])),
        ];
        let ids = |kind| untagged(kind, &all, |_| true).iter().map(|v| v.id).collect::<Vec<_>>();
        assert_eq!(ids(PackageKind::Container), [2]);
        assert!(ids(PackageKind::Npm).is_empty());
        assert!(untagged(PackageKind::Container, &all, |_| false).is_empty());
    }
}
