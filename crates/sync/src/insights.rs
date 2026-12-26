//! The numbers of a repository: who works on it, how much, and who looks at it.

use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

use github::{http::COUNTING, insights::Traffic};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Engine, Inner, PageState, Priority, Want, wants::encode};

/// Whether an answer isn't there because GitHub still counts. The page asks again then.
pub fn is_counting(state: &PageState) -> bool {
    state.error.as_ref().is_some_and(|e| e.ends_with(COUNTING))
}

pub fn contributors(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/stats/contributors"))
}

/// A year of commits, by week and day.
pub fn commit_activity(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/stats/commit_activity"))
}

/// Commits by day of the week and hour.
pub fn punch_card(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/stats/punch_card"))
}

/// Lines added and removed by week. GitHub refuses it from 10,000 commits on.
pub fn code_frequency(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/stats/code_frequency"))
}

pub fn views(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/traffic/views"))
}

pub fn clones(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/traffic/clones"))
}

pub fn popular_paths(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/traffic/popular/paths"))
}

pub fn popular_referrers(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/traffic/popular/referrers"))
}

pub fn community(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/community/profile"))
}

/// Hundred of the people who starred it, oldest first, with the time.
pub fn stars(repo: &str, page: u64) -> Want {
    Want::Accept {
        path: format!("/repos/{repo}/stargazers?per_page=100&page={page}"),
        accept: "application/vnd.github.star+json".into(),
        max_bytes: None,
    }
}

/// Starts the list of dependencies. The answer says where it will be.
pub fn sbom_report(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/dependency-graph/sbom/generate-report"))
}

/// The list itself, once `sbom_report` answered with its address.
pub fn sbom(repo: &str, sbom_url: &str) -> Option<Want> {
    let id = sbom_url.rsplit('/').next()?;
    let fine = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    // SPDX of a large repository has a few MB. A cut one can't be read at all.
    let path = format!("/repos/{repo}/dependency-graph/sbom/fetch-report/{id}");
    fine.then_some(Want::Tail { path, keep: 64 << 20 })
}

/// A hundred workflow runs since `day`, newest first.
pub fn runs_since(repo: &str, day: &str, page: u64) -> Want {
    Want::One(format!("/repos/{repo}/actions/runs?created={}&per_page=100&page={page}", encode(&format!(">={day}"))))
}

/// The jobs of every attempt of a run.
pub fn all_jobs(repo: &str, run: u64) -> Want {
    Want::One(format!("/repos/{repo}/actions/runs/{run}/jobs?filter=all&per_page=100"))
}

const PULSE: &str = "\
query Pulse($owner: String!, $name: String!, $merged: String!, $proposed: String!, $closed: String!,
  $opened: String!, $since: GitTimestamp!) {
  merged: search(type: ISSUE, first: 50, query: $merged) { ...S }
  proposed: search(type: ISSUE, first: 50, query: $proposed) { ...S }
  closed: search(type: ISSUE, first: 50, query: $closed) { ...S }
  opened: search(type: ISSUE, first: 50, query: $opened) { ...S }
  repository(owner: $owner, name: $name) {
    releases(first: 20, orderBy: { field: CREATED_AT, direction: DESC }) {
      nodes { name tagName publishedAt author { login avatarUrl } }
    }
    defaultBranchRef { name target { ... on Commit { history(first: 100, since: $since) {
      totalCount
      nodes { committedDate additions deletions parents(first: 1) { totalCount } author { name user { login avatarUrl } } }
    } } } }
  }
}
fragment S on SearchResultItemConnection {
  issueCount
  nodes {
    __typename
    ... on PullRequest { number title url createdAt closedAt mergedAt author { login avatarUrl } }
    ... on Issue { number title url createdAt closedAt author { login avatarUrl } }
  }
}
";

/// What happened since `day`, such as `2026-12-17`, or since a moment, `2026-12-17T09:00:00Z`.
pub fn pulse(repo: &str, day: &str) -> Want {
    let since = if day.contains('T') { day.to_string() } else { format!("{day}T00:00:00Z") };
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let variables = json!({
        "owner": owner, "name": name, "since": since,
        "merged": format!("repo:{repo} is:pr merged:>={day}"),
        "proposed": format!("repo:{repo} is:pr is:open created:>={day}"),
        "closed": format!("repo:{repo} is:issue closed:>={day}"),
        "opened": format!("repo:{repo} is:issue is:open created:>={day}"),
    });
    Want::Graph { name: "Pulse".into(), query: PULSE.into(), variables: variables.to_string() }
}

/// How often something was looked at on a day, and by how many.
pub type Day = (u64, u64);

/// Traffic that this Mac keeps for longer than GitHub's 14 days, by day such as `2026-12-24`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrafficHistory {
    /// Whether new days are still added.
    pub on: bool,
    pub views: BTreeMap<String, Day>,
    pub clones: BTreeMap<String, Day>,
}

impl TrafficHistory {
    /// The last day isn't over when GitHub tells about it, so the larger number is the right one.
    fn add(&mut self, traffic: &Traffic, clones: bool) {
        let days = if clones { &mut self.clones } else { &mut self.views };
        for new in &traffic.days {
            let Some(day) = new.timestamp.get(..10) else { continue };
            let known = days.entry(day.into()).or_default();
            *known = (known.0.max(new.count), known.1.max(new.uniques));
        }
    }
}

type Histories = BTreeMap<String, TrafficHistory>;

/// Ask a little more often than daily, so that no day is missed.
const DAILY: u64 = 20 * 60 * 60;

/// Held while the histories are read and written back.
static HISTORIES: Mutex<()> = Mutex::new(());

pub(crate) fn histories_key(account: u64) -> String {
    format!("traffic:{account}")
}

impl Inner {
    fn histories(&self, account: u64) -> Histories {
        self.store.setting(&histories_key(account)).ok().flatten().unwrap_or_default()
    }

    /// Remembers what GitHub just said about traffic, if the user wants that for this repository.
    pub(crate) fn keep_traffic(&self, account: u64, path: &str, body: &str) {
        let Some((repo, what)) = path.strip_prefix("/repos/").and_then(|p| p.split_once("/traffic/")) else { return };
        if !matches!(what, "views" | "clones") {
            return;
        }
        let _held = HISTORIES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.histories(account);
        let Some(history) = all.get_mut(repo).filter(|h| h.on) else { return };
        let Ok(traffic) = serde_json::from_str::<Traffic>(body) else { return };
        history.add(&traffic, what == "clones");
        let _ = self.store.set_account_setting(account, &histories_key(account), &all);
    }

    /// Asks for the traffic of the repositories whose history is kept, once a day.
    pub(crate) fn poll_traffic(&self, account: u64) {
        for (repo, _) in self.histories(account).into_iter().filter(|(_, h)| h.on) {
            for want in [views(&repo), clones(&repo)] {
                // Refused before: only opening the page asks again.
                if !self.state().page_errors.contains_key(&(account, want.key())) {
                    self.want(account, want, Priority::Background, DAILY);
                }
            }
        }
    }
}

impl Engine {
    pub fn traffic_history(&self, account: u64, repo: &str) -> TrafficHistory {
        self.inner.histories(account).remove(repo).unwrap_or_default()
    }

    /// Starts or stops keeping the traffic of a repository. What was kept stays.
    pub fn keep_traffic(&self, account: u64, repo: &str, on: bool) {
        {
            let _held = HISTORIES.lock().unwrap_or_else(PoisonError::into_inner);
            let mut all = self.inner.histories(account);
            all.entry(repo.into()).or_default().on = on;
            let _ = self.inner.store.set_account_setting(account, &histories_key(account), &all);
        }
        for want in [views(repo), clones(repo)] {
            if let Ok(Some(page)) = self.inner.store.page(account, &want.key()) {
                self.inner.keep_traffic(account, &want.key(), &page.body);
            }
        }
    }

    pub fn forget_traffic(&self, account: u64, repo: &str) {
        let _held = HISTORIES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.inner.histories(account);
        all.remove(repo);
        let _ = self.inner.store.set_account_setting(account, &histories_key(account), &all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_keeps_its_largest_numbers() {
        let traffic = |days: &[(&str, u64, u64)]| Traffic {
            days: days
                .iter()
                .map(|(day, count, uniques)| github::insights::TrafficDay {
                    timestamp: format!("{day}T00:00:00Z"),
                    count: *count,
                    uniques: *uniques,
                })
                .collect(),
            ..Default::default()
        };
        let mut history = TrafficHistory::default();
        history.add(&traffic(&[("2026-12-01", 10, 3), ("2026-12-02", 2, 1)]), false);
        history.add(&traffic(&[("2026-12-02", 9, 4), ("2026-12-03", 1, 1)]), false);
        history.add(&traffic(&[("2026-12-03", 0, 0)]), false);
        let days: Vec<_> = history.views.into_iter().collect();
        assert_eq!(
            days,
            [("2026-12-01".into(), (10, 3)), ("2026-12-02".into(), (9, 4)), ("2026-12-03".into(), (1, 1))]
        );
        assert!(history.clones.is_empty());
    }

    #[test]
    fn a_report_is_only_asked_for_by_its_id() {
        let at = |url| sbom("o/r", url).map(|w| w.key());
        let good = "https://api.github.com/repos/o/r/dependency-graph/sbom/fetch-report/8d4f-1";
        assert_eq!(at(good).as_deref(), Some("text:/repos/o/r/dependency-graph/sbom/fetch-report/8d4f-1"));
        assert_eq!(at("https://example.org/x?y=1"), None);
    }
}
