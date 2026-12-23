//! Runs that the user wants to hear about when they end. Kept in the settings, so that a restart
//! doesn't lose them.

use serde::{Deserialize, Serialize};
use store::Store;

const KEY: &str = "watched-runs";
/// Each one is asked about every minute.
const MOST: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchedRun {
    pub account: u64,
    pub repo: String,
    pub run: u64,
}

pub fn watched(store: &Store) -> Vec<WatchedRun> {
    store.setting(KEY).ok().flatten().unwrap_or_default()
}

/// Adds or removes a run. The oldest go when there are too many.
pub fn watch(store: &Store, run: &WatchedRun, on: bool) {
    let mut all = watched(store);
    all.retain(|r| r != run);
    if on {
        all.push(run.clone());
    }
    let extra = all.len().saturating_sub(MOST);
    all.drain(..extra);
    let _ = store.set_setting(KEY, &all);
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_run_is_watched_once_and_not_forever() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        let run = |run| WatchedRun { account: 1, repo: "o/r".into(), run };
        watch(&store, &run(7), true);
        watch(&store, &run(7), true);
        assert_eq!(watched(&store), [run(7)]);
        watch(&store, &run(7), false);
        assert!(watched(&store).is_empty());
        (0..30).for_each(|n| watch(&store, &run(n), true));
        assert_eq!((watched(&store).len(), watched(&store)[0].run), (MOST, 10));
    }
}
