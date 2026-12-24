//! One round of requested reviews per account.

use std::collections::HashSet;

use github::models::{Issue, SearchPage};
use gpui_kit::*;
use sync::{Priority, Want, wants::search};

use crate::{
    Hub, Route,
    search::{api_query, repo_of},
};

pub const QUERY: &str = "is:open review-requested:@me";

pub fn want() -> Want {
    search(&api_query(QUERY, true), "created", 1)
}

type Pull = (String, u64);

#[derive(Default)]
pub(crate) struct Round {
    visited: HashSet<Pull>,
    pending: bool,
}

fn same(a: &Pull, b: &Pull) -> bool {
    a.1 == b.1 && a.0.eq_ignore_ascii_case(&b.0)
}

fn next(
    items: impl IntoIterator<Item = Pull>,
    total: u64,
    visited: &HashSet<Pull>,
    current: Option<&Pull>,
) -> (Option<Pull>, u64) {
    let mut first = None;
    let mut left = total;
    for item in items {
        if current.is_some_and(|p| same(p, &item)) || visited.iter().any(|p| same(p, &item)) {
            left = left.saturating_sub(1);
        } else if first.is_none() {
            first = Some(item);
        }
    }
    (first, left)
}

impl Hub {
    fn reviews(&self, account: u64) -> Option<(Option<Pull>, u64)> {
        let page = self.saved::<SearchPage<Issue>>(account, &want())?;
        let items = page.items.iter().map(|issue| (repo_of(&issue.repository_url).to_owned(), issue.number));
        Some(next(items, page.total_count, &self.rounds.get(&account)?.visited, None))
    }

    pub fn reviews_left(&self, account: u64, repo: &str, number: u64) -> Option<u64> {
        let round = self.rounds.get(&account)?;
        if !round.visited.contains(&(repo.to_ascii_lowercase(), number)) {
            return None;
        }
        self.reviews(account).map(|(_, left)| left)
    }

    pub fn next_review(&mut self, account: u64, current: Option<Pull>, cx: &mut Context<Self>) {
        // Asked from elsewhere after all were seen: those that still wait come again.
        let all_seen = matches!(self.reviews(account), Some((None, _)));
        let round = self.rounds.entry(account).or_default();
        match current {
            Some((repo, number)) => drop(round.visited.insert((repo.to_ascii_lowercase(), number))),
            None if all_seen => round.visited.clear(),
            None => {}
        }
        round.pending = true;
        self.engine.want(account, want(), Priority::Now, 60);
        self.advance_review(account, cx);
    }

    pub(crate) fn review_changed(&mut self, account: u64, key: &str, cx: &mut Context<Self>) {
        let Some(round) = self.rounds.get(&account) else { return };
        if key != want().key() {
            return;
        }
        if round.pending {
            if self.engine.page_state(account, key).error.is_some() {
                self.rounds.remove(&account);
            } else {
                self.advance_review(account, cx);
            }
        }
        cx.refresh_windows();
    }

    fn advance_review(&mut self, account: u64, cx: &mut Context<Self>) {
        let Some((next, _)) = self.reviews(account) else { return };
        if let Some((repo, number)) = next {
            let round = self.rounds.entry(account).or_default();
            round.pending = false;
            round.visited.insert((repo.to_ascii_lowercase(), number));
            self.open(account, Route::pull(repo, number), false, cx);
        } else {
            self.finish_reviews(account, cx);
        }
    }

    pub(crate) fn finish_reviews(&mut self, account: u64, cx: &mut Context<Self>) {
        self.rounds.remove(&account);
        self.open(account, Route::Pulls(QUERY.into()), false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{HashSet, next};

    #[test]
    fn skips_current_and_visited_in_page_order() {
        let visited = HashSet::from([("A/B".into(), 1), ("gone".into(), 2)]);
        let items = [("a/b".into(), 1), ("a/b".into(), 2), ("a/c".into(), 1), ("a/b".into(), 3)];
        assert_eq!(next(items, 12, &visited, Some(&("A/B".into(), 2))), (Some(("a/c".into(), 1)), 10));
    }

    #[test]
    fn exhausted_page_counts_current_once_and_never_underflows() {
        let item = ("a/b".into(), 1);
        let visited = HashSet::from([item.clone()]);
        for (total, left) in [(3, 2), (1, 0), (0, 0)] {
            assert_eq!(next([item.clone()], total, &visited, Some(&item)), (None, left));
        }
        assert_eq!(next([], 0, &visited, None), (None, 0));
    }
}
