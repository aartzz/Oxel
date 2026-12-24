//! Deleting packages and their versions, and bringing them back.
//!
//! None of this goes through the outbox. It is sent once, while the person looks at the dialog, and
//! never repeated: nobody expects a package to go because Oxel found a connection again.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::Store;

use crate::{
    Engine, Inner, Priority,
    packages::{self, Owner, PackageAt},
    patch::Pages,
};

/// How long GitHub keeps what was deleted.
pub const KEPT_DAYS: u64 = 30;
const KEPT: u64 = KEPT_DAYS * 24 * 60 * 60;

/// `version` is the number of one version. Without it the whole package is meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageFate {
    Delete { version: Option<u64> },
    Restore { version: Option<u64> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageOutcome {
    Done,
    Refused(String),
    /// No answer came, so nobody knows whether it was done.
    Unknown,
}

/// A package that Oxel deleted. GitHub's API has no list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedPackage {
    pub at: PackageAt,
    /// In Unix seconds.
    pub when: u64,
}

fn key(account: u64) -> String {
    format!("deleted-packages:{account}")
}

/// The packages that Oxel deleted and GitHub still keeps, the last one first.
pub fn deleted_packages(store: &Store, account: u64) -> Vec<DeletedPackage> {
    let mut all: Vec<DeletedPackage> = store.setting(&key(account)).ok().flatten().unwrap_or_default();
    all.retain(|gone| gone.when + KEPT > github::auth::now());
    all
}

impl From<ApiError> for PackageOutcome {
    fn from(error: ApiError) -> Self {
        if error.may_have_arrived() || matches!(error, ApiError::Decode(_)) {
            Self::Unknown
        } else {
            Self::Refused(error.to_string())
        }
    }
}

pub(crate) fn version_path(at: &PackageAt, version: u64) -> String {
    format!("{}/versions/{version}", at.path())
}

impl PackageFate {
    /// The permission beyond the usual ones that GitHub wants for it.
    pub fn scope(&self) -> &'static str {
        match self {
            Self::Delete { .. } => "delete:packages",
            Self::Restore { .. } => "write:packages",
        }
    }

    pub(crate) fn send(&self, client: &Client, at: &PackageAt) -> PackageOutcome {
        let (Self::Delete { version } | Self::Restore { version }) = self;
        let path = version.map_or_else(|| at.path(), |id| version_path(at, id));
        let answer = match self {
            Self::Delete { .. } => client.write(Method::DELETE, &path, None),
            Self::Restore { .. } => client.write(Method::POST, &format!("{path}/restore"), None),
        };
        answer.map_or_else(Into::into, |_| PackageOutcome::Done)
    }
}

impl Engine {
    /// Does it now, once, and says how it went.
    pub fn decide_package(
        &self,
        account: u64,
        at: PackageAt,
        fate: PackageFate,
    ) -> async_channel::Receiver<PackageOutcome> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let outcome = match inner.client(account) {
                Some(client) => fate.send(&client, &at),
                None => PackageOutcome::Refused(ApiError::SignedOut.to_string()),
            };
            if outcome == PackageOutcome::Done {
                let _ = inner.package_changed(account, &at, &fate);
            }
            if !matches!(outcome, PackageOutcome::Refused(_)) {
                inner.ask_package(account, &at);
            }
            let _ = tx.try_send(outcome);
        });
        rx
    }
}

impl Inner {
    /// Takes what is gone out of the saved pages, so that nobody can delete it a second time.
    pub(crate) fn package_changed(&self, account: u64, at: &PackageAt, fate: &PackageFate) -> store::Result<()> {
        let mut pages = Pages::saved(account, &self.store);
        let mut without = |prefix: &str, words: &str, field: &str, value: Value| {
            pages.patch_only(prefix, words, |doc| {
                if let Some(list) = doc.as_array_mut() {
                    list.retain(|one| one[field] != value);
                }
            })
        };
        let versions = format!("{}/versions?", at.path());
        match fate {
            PackageFate::Delete { version: Some(id) } => {
                without(&format!("{versions}per_page"), &id.to_string(), "id", (*id).into())
            }
            PackageFate::Restore { version: Some(id) } => {
                without(&format!("{versions}state=deleted"), &id.to_string(), "id", (*id).into())
            }
            PackageFate::Delete { version: None } => {
                self.remember_deleted(account, at, true)?;
                let list = packages::list(&at.owner, at.kind).key();
                without(&list, &at.name, "name", at.name.as_str().into())
            }
            PackageFate::Restore { version: None } => self.remember_deleted(account, at, false),
        }
    }

    fn remember_deleted(&self, account: u64, at: &PackageAt, gone: bool) -> store::Result<()> {
        // Two at once would lose one of them.
        let _pages = self.pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut all = deleted_packages(&self.store, account);
        all.retain(|other| other.at != *at);
        if gone {
            all.insert(0, DeletedPackage { at: at.clone(), when: github::auth::now() });
        }
        self.store.set_setting(&key(account), &all)
    }

    pub(crate) fn ask_package(&self, account: u64, at: &PackageAt) {
        let lists = [packages::package(at), packages::versions(at), packages::list(&at.owner, at.kind)];
        for want in lists.into_iter().chain(packages::deleted_versions(at)) {
            self.want(account, want, Priority::Now, 0);
        }
    }
}

/// Whether this account may see what was deleted, and so bring it back.
pub fn can_restore(owner: &Owner) -> bool {
    !matches!(owner, Owner::User(_))
}
