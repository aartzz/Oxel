//! Looks for a newer Oxel among its releases on GitHub, about once a day.
//!
//! It only says so. Oxel doesn't replace itself: that needs builds that macOS can verify,
//! and those need a paid Apple Developer account.

use std::time::Duration;

use github::code::Release;
use gpui_kit::*;
use sync::{Priority, Want};

use crate::Hub;

/// Where Oxel is developed.
pub const HOME: &str = "froziiik/Oxel";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const DAY: u64 = 86_400;

fn latest() -> Want {
    Want::rest(format!("/repos/{HOME}/releases/latest"))
}

/// `v1.2.3` or `1.2`, as numbers that compare. Previews such as `1.3.0-beta` don't count.
fn parse(version: &str) -> Option<[u64; 3]> {
    let mut numbers = [0; 3];
    let mut parts = version.trim().trim_start_matches('v').split('.');
    for (i, slot) in numbers.iter_mut().enumerate() {
        match parts.next() {
            Some(part) => *slot = part.parse().ok()?,
            None if i == 0 => return None,
            None => {}
        }
    }
    parts.next().is_none().then_some(numbers)
}

/// Whether a release is newer than this version. A preview such as `0.1.0-dev1` comes before `0.1.0`.
fn newer(tag: &str, than: &str) -> bool {
    let (than, preview) = than.split_once('-').map_or((than, false), |(than, _)| (than, true));
    parse(tag).zip(parse(than)).is_some_and(|(tag, than)| tag > than || preview && tag == than)
}

impl Hub {
    /// The version to update to, if there is a newer one.
    pub fn update(&self) -> Option<String> {
        if !self.settings.updates.check {
            return None;
        }
        let account = self.main_account()?.id;
        let release: Release = self.store.page_as(account, &latest().key()).ok()??;
        let tag = release.tag_name;
        (!release.draft && !release.prerelease && newer(&tag, VERSION)).then(|| tag.trim_start_matches('v').into())
    }

    pub(crate) fn look_for_updates(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // Everything on screen comes first.
            let mut pause = Duration::from_secs(20);
            loop {
                cx.background_executor().timer(pause).await;
                pause = Duration::from_secs(6 * 3600);
                let look = |hub: &mut Self, _: &mut Context<Self>| {
                    if let Some(account) = hub.main_account().filter(|_| hub.settings.updates.check) {
                        hub.engine.want(account.id, latest(), Priority::Background, DAY);
                    }
                };
                if this.update(cx, look).is_err() {
                    return;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn only_newer_versions_count() {
        assert!(newer("v0.2.0", "0.1.9"));
        assert!(newer("0.10", "0.9.3"));
        assert!(newer("1", "0.9.3"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("v0.0.9", "0.1.0"));
        assert!(!newer("v0.2.0-beta", "0.1.0"));
        assert!(!newer("nightly", "0.1.0"));
        assert!(!newer("", "0.1.0"));
        assert!(!newer("1.2.3.4", "0.1.0"));
    }

    #[test]
    fn a_preview_hears_about_its_release() {
        assert!(newer("v0.1.0", "0.1.0-dev1"));
        assert!(newer("v0.1.1", "0.1.0-dev1"));
        assert!(!newer("v0.0.9", "0.1.0-dev1"));
        assert!(!newer("v0.1.0-dev2", "0.1.0-dev1"));
    }

    #[test]
    fn this_version_can_be_compared() {
        assert!(newer("999", VERSION));
    }
}
