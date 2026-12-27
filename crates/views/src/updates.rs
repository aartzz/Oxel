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

/// The newest releases. `releases/latest` would leave out previews.
fn latest() -> Want {
    Want::One(format!("/repos/{HOME}/releases?per_page=20"))
}

/// A part of what comes after the `-` of a preview. Numbers come before words, as semantic versions have it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(u64),
    Word(String),
}

/// `v1.2.3`, `1.2` or `1.3.0-rc.2`, so that they compare.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: [u64; 3],
    /// A preview comes before its release.
    released: bool,
    preview: Vec<Part>,
}

fn parse(version: &str) -> Option<Version> {
    let version = version.trim().trim_start_matches('v');
    let version = version.split_once('+').map_or(version, |(version, _)| version);
    let (plain, preview) = version.split_once('-').map_or((version, None), |(plain, preview)| (plain, Some(preview)));
    let mut numbers = [0; 3];
    let mut parts = plain.split('.');
    for (i, slot) in numbers.iter_mut().enumerate() {
        match parts.next() {
            Some(part) => *slot = part.parse().ok()?,
            None if i == 0 => return None,
            None => {}
        }
    }
    if parts.next().is_some() {
        return None;
    }
    let mut all = vec![];
    // "rc10" is a word and a number, or it would come before "rc2".
    for part in preview.unwrap_or_default().split('.') {
        let digits = part.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (word, number) = part.split_at(digits);
        if !word.is_empty() {
            all.push(Part::Word(word.into()));
        }
        all.extend(number.parse().ok().map(Part::Number));
    }
    Some(Version { numbers, released: preview.is_none(), preview: all })
}

/// The newest of `releases` that is newer than this version. Previews are only for who has one.
fn newest<'a>(releases: &'a [Release], than: &str) -> Option<&'a str> {
    let than = parse(than)?;
    let fits = |release: &&Release| !release.draft && (!release.prerelease || !than.released);
    let versions = releases.iter().filter(fits).filter_map(|release| {
        let version = parse(&release.tag_name)?;
        (version > than && (version.released || !than.released)).then_some((version, release.tag_name.as_str()))
    });
    versions.max().map(|(_, tag)| tag)
}

impl Hub {
    /// The version to update to, if there is a newer one.
    pub fn update(&self) -> Option<String> {
        if !self.settings.updates.check {
            return None;
        }
        let account = self.main_account()?.id;
        let releases: Vec<Release> = self.store.page_as(account, &latest().key()).ok()??;
        newest(&releases, VERSION).map(|tag| tag.trim_start_matches('v').into())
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

    fn best(tags: &[&str], than: &str) -> Option<String> {
        let release =
            |tag: &&str| Release { tag_name: tag.to_string(), prerelease: tag.contains('-'), ..Default::default() };
        let releases: Vec<Release> = tags.iter().map(release).collect();
        newest(&releases, than).map(String::from)
    }

    #[test]
    fn only_newer_versions_count() {
        let newer = |tag, than| best(&[tag], than).is_some();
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
    fn a_preview_hears_about_later_previews_and_its_release() {
        let newer = |tag, than| best(&[tag], than).is_some();
        assert!(newer("v0.1.0", "0.1.0-dev.1"));
        assert!(newer("v0.1.1", "0.1.0-dev.1"));
        assert!(!newer("v0.0.9", "0.1.0-dev.1"));
        assert!(newer("v0.1.0-rc.1", "0.1.0-dev.1"));
        assert!(newer("v0.1.0-rc.10", "0.1.0-rc.9"));
        assert!(newer("v0.1.0-dev.10", "0.1.0-dev.9"));
        assert!(newer("v0.1.0", "0.1.0-rc.1"));
        assert!(!newer("v0.1.0-rc.1", "0.1.0-rc.1"));
        assert!(!newer("v0.1.0-dev.2", "0.1.0-rc.1"));
        assert_eq!(best(&["v0.1.0-rc.2", "v0.1.0", "v0.1.0-rc.3"], "0.1.0-rc.1").as_deref(), Some("v0.1.0"));
    }

    #[test]
    fn this_version_can_be_compared() {
        assert_eq!(best(&["999"], VERSION).as_deref(), Some("999"));
    }
}
