//! Polling the inbox.

use std::{fmt::Write, sync::Arc, time::Duration};

use github::{ApiError, Client, Fetched, http::JSON, models::Notification};
use store::{Check, InboxPage, Item, ItemState, now};

use crate::{Health, Inner};

/// 1,000 threads. GitHub itself forgets old ones after some months.
const MAX_PAGES: usize = 20;
/// Older pages change rarely: only when something was read or done elsewhere.
const OLDER_EVERY: u64 = 5 * 60;
/// Issues and pull requests to look up in one GraphQL query, which costs one point.
const LOOK_UP: usize = 50;
/// Unread threads to have ready before they are opened.
const LOAD_AHEAD: usize = 25;

enum Next {
    Poll,
    Stop,
}

impl Inner {
    pub(crate) fn poll_inbox(self: &Arc<Self>, account: u64, epoch: u64) {
        let mut older_at = 0;
        let mut failures = 0u32;
        let mut everything = true;
        loop {
            let Some(client) = self.client(account) else { return };
            self.set_status(account, |s| s.syncing = true);
            let everything_now = everything || now() >= older_at + OLDER_EVERY;
            let result = self.sync_inbox(account, &client, everything_now);
            let pause = match &result {
                Ok(asked) => {
                    failures = 0;
                    if everything_now {
                        older_at = now();
                    }
                    asked.unwrap_or_default().max(self.config.poll_every)
                }
                Err(ApiError::RateLimited { until }) => Duration::from_secs(until.saturating_sub(now()).clamp(5, 3600)),
                Err(e) if e.is_temporary() => {
                    failures += 1;
                    self.config.poll_every.min(Duration::from_secs(5 << failures.min(4)))
                }
                Err(_) => self.config.poll_every.max(Duration::from_secs(60)),
            };
            self.set_status(account, |s| {
                s.syncing = false;
                match &result {
                    // Signing out failed while this ran. That matters more.
                    _ if matches!(s.health, Health::StillSignedIn(_)) => {}
                    Ok(_) => (s.health, s.synced_at) = (Health::Fine, Some(now())),
                    Err(e) => s.health = e.into(),
                }
            });
            if result.is_ok() {
                self.poll_traffic(account);
            }
            let next = self.wait(Some(pause), |state| {
                let stop = state.stop;
                match state.accounts.get_mut(&account) {
                    Some(live) if !live.stop && !stop && live.epoch == epoch => {
                        std::mem::take(&mut live.poll_now).then_some(Next::Poll)
                    }
                    _ => Some(Next::Stop),
                }
            });
            match next {
                Some(Next::Stop) => return,
                // The user asked, so look at everything.
                Some(Next::Poll) => everything = true,
                None => everything = false,
            }
        }
    }

    /// Returns how long GitHub wants us to wait.
    fn sync_inbox(
        self: &Arc<Self>,
        account: u64,
        client: &Client,
        everything: bool,
    ) -> Result<Option<Duration>, ApiError> {
        let mut path = "/notifications?all=true&per_page=50".to_string();
        // The oldest time on the page before. Saved as each page's body, because an
        // unchanged page doesn't say.
        let mut after: Option<String> = None;
        let mut asked = None;
        for n in 1..=MAX_PAGES {
            let key = format!("inbox#{n}");
            let saved = self.store.page(account, &key).unwrap_or_default();
            let etag = saved.as_ref().and_then(|p| p.etag.as_deref());
            let (oldest, next, wait) = match client.fetch(&path, JSON, etag)? {
                Fetched::Unchanged { poll_after } => {
                    let saved = saved.unwrap_or(store::SavedPage {
                        body: String::new(),
                        etag: None,
                        next: None,
                        fetched_at: 0,
                    });
                    (saved.body, saved.next, poll_after)
                }
                Fetched::New(page) => {
                    let threads: Vec<Notification> = page.parse()?;
                    let oldest = threads.last().map(|t| t.updated_at.clone()).unwrap_or_default();
                    let part = InboxPage { threads: &threads, after: after.as_deref(), is_last: page.next.is_none() };
                    {
                        let _still = self.hold_pages();
                        self.store
                            .save_inbox_page(account, &part)
                            .and_then(|()| self.reapply_to_inbox(account))
                            .and_then(|()| {
                                self.store.save_page(account, &key, &oldest, page.etag.as_deref(), page.next.as_deref())
                            })
                            .map_err(local)?;
                    }
                    (oldest, page.next, page.poll_after)
                }
            };
            asked = asked.max(wait);
            if n == 1 {
                self.look_up_items(account, client)?;
            }
            match next {
                Some(next) if everything => (path, after) = (next, Some(oldest)),
                _ => break,
            }
        }
        while self.look_up_items(account, client)? {}
        self.load_unread(account).map_err(local)?;
        Ok(asked)
    }

    /// Fetches what unread threads point at, so they open at once and offline.
    fn load_unread(self: &Arc<Self>, account: u64) -> store::Result<()> {
        for t in self.store.threads_to_load(account, LOAD_AHEAD)? {
            // One that can't be read isn't asked for again until it has news.
            let inserted = {
                let mut state = self.state();
                if state.loaded_ahead.len() > 2_000 {
                    state.loaded_ahead.clear();
                }
                state.loaded_ahead.insert((account, format!("{}#{}@{}", t.repo, t.number, t.at)))
            };
            if inserted {
                self.prefetch(account, &t.repo, t.number, t.is_pr, 0);
            }
        }
        Ok(())
    }

    /// Finds out whether the inbox's issues and pull requests are open, merged and so on.
    /// Returns whether there may be more to look up.
    fn look_up_items(&self, account: u64, client: &Client) -> Result<bool, ApiError> {
        let checks = self.store.items_to_check(account, LOOK_UP).map_err(local)?;
        if checks.is_empty() || !client.budgets().graphql.allows_background() {
            return Ok(false);
        }
        let (query, variables) = item_query(&checks);
        // Repositories we may not read come back as errors next to the good ones.
        let (data, _) = client.graphql_partial(&query, variables)?;
        let items: Vec<Item> = checks
            .iter()
            .enumerate()
            .filter_map(|(i, c)| read_item(&c.repo, c.number, &data[format!("r{i}")]["item"]))
            .collect();
        self.store.save_items(account, &items).map_err(local)?;
        self.store.items_checked(account, &checks).map_err(local)?;
        Ok(checks.len() == LOOK_UP)
    }
}

pub(crate) fn local(e: store::StoreError) -> ApiError {
    ApiError::Status { status: 0, message: e.to_string() }
}

fn item_query(checks: &[Check]) -> (String, serde_json::Value) {
    let mut variables = serde_json::Map::new();
    let (mut head, mut body) = (String::new(), String::new());
    for (i, c) in checks.iter().enumerate() {
        let (owner, name) = c.repo.split_once('/').unwrap_or_default();
        let _ = write!(head, "$o{i}:String!,$n{i}:String!,");
        let _ = write!(
            body,
            "r{i}:repository(owner:$o{i},name:$n{i}){{item:issueOrPullRequest(number:{}){{...I ...P}}}}",
            c.number
        );
        variables.insert(format!("o{i}"), owner.into());
        variables.insert(format!("n{i}"), name.into());
    }
    let query = format!(
        "query({head}){{{body}}}
         fragment I on Issue{{__typename title state stateReason updatedAt author{{login}}
             labels(first:20){{nodes{{name}}}}}}
         fragment P on PullRequest{{__typename title state isDraft updatedAt author{{login}}
             labels(first:20){{nodes{{name}}}}
             commits(last:1){{nodes{{commit{{statusCheckRollup{{state}}}}}}}}}}"
    );
    (query, variables.into())
}

fn read_item(repo: &str, number: u64, v: &serde_json::Value) -> Option<Item> {
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    let is_pr = v["__typename"].as_str()? == "PullRequest";
    let state = match (v["state"].as_str()?, v["stateReason"].as_str()) {
        ("OPEN", _) if v["isDraft"] == true => ItemState::Draft,
        ("OPEN", _) => ItemState::Open,
        ("MERGED", _) => ItemState::Merged,
        (_, Some("NOT_PLANNED" | "DUPLICATE")) => ItemState::NotPlanned,
        _ => ItemState::Closed,
    };
    let labels = v["labels"]["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let checks = match v["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"].as_str() {
        Some("SUCCESS") => "passing",
        Some("FAILURE" | "ERROR") => "failing",
        Some(_) => "pending",
        None => "",
    };
    Some(Item {
        labels: labels.iter().filter_map(|l| l["name"].as_str()).map(Into::into).collect(),
        checks: checks.into(),
        repo: repo.into(),
        number,
        is_pr,
        title: text("title"),
        state,
        author: v["author"]["login"].as_str().unwrap_or("ghost").into(),
        updated_at: text("updatedAt"),
    })
}
