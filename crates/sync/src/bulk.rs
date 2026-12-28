//! One change made to many issues and pull requests, sent one by one.
//!
//! Each item is an entry of its own in the outbox. Beside them, the setting `bulk:<account>` says which entries belong
//! together. Unlike other changes they show in the pages only once GitHub has them, so stopping has nothing to put back.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{Change, OutboxEntry, OutboxState, Store};

use crate::{Action, Edit, Engine, Inner, editing, patch::Pages};

pub struct BulkItem {
    pub repo: String,
    pub number: u64,
    /// Must be harmless to send twice, and without files.
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Waiting,
    Sending,
    Sent,
    /// With GitHub's words. The entry waits in the outbox for the user to decide.
    Refused(String),
    /// Stopped before it went out.
    TakenBack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkPart {
    pub repo: String,
    pub number: u64,
    pub entry: i64,
    pub step: Step,
}

/// How far a change of many has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bulk {
    pub id: i64,
    /// What it does, for the user.
    pub name: String,
    pub started_at: u64,
    pub parts: Vec<BulkPart>,
}

impl Bulk {
    pub fn count(&self, wanted: impl Fn(&Step) -> bool) -> usize {
        self.parts.iter().filter(|part| wanted(&part.step)).count()
    }

    pub fn is_running(&self) -> bool {
        self.parts.iter().any(|part| matches!(part.step, Step::Waiting | Step::Sending))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Record {
    id: i64,
    name: String,
    started_at: u64,
    parts: Vec<(i64, String, u64)>,
    /// Entries that must not go out any more. Written down before they are taken out, so that neither a restart
    /// nor a lost connection sends one after all.
    #[serde(default)]
    cut: Vec<i64>,
}

fn key(account: u64) -> String {
    format!("bulk:{account}")
}

pub(crate) fn records(store: &Store, account: u64) -> store::Result<Vec<Record>> {
    Ok(store.setting(&key(account))?.unwrap_or_default())
}

pub(crate) fn has(records: &[Record], entry: i64) -> bool {
    records.iter().any(|record| record.parts.iter().any(|(id, ..)| *id == entry))
}

fn is_cut(records: &[Record], entry: i64) -> bool {
    records.iter().any(|record| record.cut.contains(&entry))
}

impl Engine {
    /// Queues the same change for many. `None` if there is nothing to do.
    pub fn bulk(&self, account: u64, name: &str, items: Vec<BulkItem>) -> store::Result<Option<i64>> {
        if items.is_empty() {
            return Ok(None);
        }
        debug_assert!(items.iter().all(|item| item.action.may_be_bulk()));
        let actions = items.iter().map(|item| serde_json::to_string(&item.action)).collect::<Result<Vec<_>, _>>()?;
        let store = &self.inner.store;
        let id = {
            let _still = self.inner.hold_pages();
            // Those that are over and hold nothing the user has to decide on.
            let entries = store.outbox(Some(account))?;
            let mut records = records(store, account)?;
            records.retain(|record| entries.iter().any(|entry| record.parts.iter().any(|(id, ..)| *id == entry.id)));
            let ids = store.queue_together(account, &actions, &key(account), |ids| {
                let parts = ids.iter().zip(items).map(|(id, item)| (*id, item.repo, item.number)).collect();
                records.push(Record { id: ids[0], name: name.into(), started_at: store::now(), parts, cut: vec![] });
                records
            })?;
            ids[0]
        };
        self.inner.outbox_changed();
        Ok(Some(id))
    }

    /// The changes of many that are on their way or ended since the last one, oldest first.
    pub fn bulks(&self, account: u64) -> store::Result<Vec<Bulk>> {
        let store = &self.inner.store;
        // An entry leaves the outbox when it was sent and when it was taken back, and only the records tell which.
        // So both have to be of the same moment.
        let mut records = self::records(store, account)?;
        let entries = loop {
            if records.is_empty() {
                return Ok(vec![]);
            }
            let entries = store.outbox(Some(account))?;
            let after = self::records(store, account)?;
            if after == records {
                break entries;
            }
            records = after;
        };
        let step = |id: i64, cut: &[i64]| match entries.iter().find(|entry| entry.id == id) {
            None if cut.contains(&id) => Step::TakenBack,
            None => Step::Sent,
            Some(entry) => match entry.state {
                OutboxState::Waiting | OutboxState::Held => Step::Waiting,
                OutboxState::Sending => Step::Sending,
                OutboxState::Failed => Step::Refused(entry.error.clone().unwrap_or_default()),
            },
        };
        Ok(records
            .into_iter()
            .map(|Record { id, name, started_at, parts, cut }| {
                let parts = parts
                    .into_iter()
                    .map(|(entry, repo, number)| BulkPart { repo, number, entry, step: step(entry, &cut) })
                    .collect();
                Bulk { id, name, started_at, parts }
            })
            .collect())
    }

    /// Takes back what wasn't sent yet. The one on its way may still arrive.
    pub fn stop_bulk(&self, account: u64, id: i64) -> store::Result<()> {
        let store = &self.inner.store;
        let _still = self.inner.hold_pages();
        let mut records = records(store, account)?;
        let Some(record) = records.iter_mut().find(|record| record.id == id) else { return Ok(()) };
        let unsent: Vec<OutboxEntry> = store
            .outbox(Some(account))?
            .into_iter()
            .filter(|entry| entry.state != OutboxState::Failed && record.parts.iter().any(|(id, ..)| *id == entry.id))
            .collect();
        record.cut.extend(unsent.iter().map(|entry| entry.id));
        store.set_setting(&key(account), &records)?;
        for entry in unsent {
            store.replace_unsent(&entry, None)?;
        }
        Ok(())
    }

    /// Forgets one that is over, with what GitHub refused in it.
    pub fn close_bulk(&self, account: u64, id: i64) -> store::Result<()> {
        if self.bulks(account)?.iter().any(|bulk| bulk.id == id && bulk.is_running()) {
            return Ok(());
        }
        let store = &self.inner.store;
        let _still = self.inner.hold_pages();
        let mut records = records(store, account)?;
        let Some(at) = records.iter().position(|record| record.id == id) else { return Ok(()) };
        let record = records.remove(at);
        for entry in store.outbox(Some(account))? {
            if entry.state == OutboxState::Failed && record.parts.iter().any(|(id, ..)| *id == entry.id) {
                store.unqueue(account, entry.id)?;
            }
        }
        store.set_setting(&key(account), &records)?;
        store.announce(Change::Outbox(account));
        Ok(())
    }
}

impl Inner {
    pub(crate) fn is_bulk(&self, account: u64, entry: i64) -> bool {
        records(&self.store, account).is_ok_and(|records| has(&records, entry))
    }

    /// Whether an entry may still go out. Call it while holding the pages.
    pub(crate) fn set_cut(&self, account: u64, entry: i64, cut: bool) -> store::Result<()> {
        let mut records = records(&self.store, account)?;
        let Some(record) = records.iter_mut().find(|record| record.parts.iter().any(|(id, ..)| *id == entry)) else {
            return Ok(());
        };
        if record.cut.contains(&entry) == cut {
            return Ok(());
        }
        match cut {
            true => record.cut.push(entry),
            false => record.cut.retain(|id| *id != entry),
        }
        self.store.set_setting(&key(account), &records)
    }

    /// Marks an entry as on its way. `false` if it was stopped or changed a moment ago.
    pub(crate) fn claim_bulk(&self, entry: &OutboxEntry) -> store::Result<bool> {
        let _still = self.hold_pages();
        if is_cut(&records(&self.store, entry.account)?, entry.id) {
            self.store.unqueue(entry.account, entry.id)?;
            return Ok(false);
        }
        self.store.claim(entry)
    }

    /// It didn't get through, and waits again unless it was stopped meanwhile.
    pub(crate) fn release_bulk(&self, account: u64, entry: i64) -> store::Result<()> {
        let _still = self.hold_pages();
        match is_cut(&records(&self.store, account)?, entry) {
            true => self.store.unqueue(account, entry),
            false => self.store.set_outbox_state(account, entry, OutboxState::Waiting),
        }
    }

    /// GitHub answered, so it wasn't taken back, whatever was wanted meanwhile. Or the user sends it again.
    pub(crate) fn keep_bulk(&self, account: u64, entry: i64) -> store::Result<()> {
        let _still = self.hold_pages();
        self.set_cut(account, entry, false)
    }

    /// Shows a change that GitHub has, also in the lists.
    pub(crate) fn show_bulk(&self, account: u64, action: &Action) -> store::Result<()> {
        let _still = self.hold_pages();
        action.apply(account, &self.store)?;
        match action {
            Action::Edit { repo, number, edit } => in_lists(account, &self.store, repo, *number, edit),
            _ => Ok(()),
        }
    }

    /// What may go out next. Something the user does to another thread needn't wait for forty others.
    pub(crate) fn next_to_send(&self, entries: Vec<OutboxEntry>) -> Option<OutboxEntry> {
        let mut waiting: Vec<OutboxEntry> =
            entries.into_iter().filter(|entry| entry.state == OutboxState::Waiting).collect();
        let mut by_account: std::collections::HashMap<u64, Vec<Record>> = std::collections::HashMap::new();
        let mut passed: Vec<(u64, String, u64)> = vec![];
        let mut overtakes = None;
        for (at, entry) in waiting.iter().enumerate() {
            let records = by_account
                .entry(entry.account)
                .or_insert_with(|| records(&self.store, entry.account).unwrap_or_default());
            let part = records.iter().flat_map(|record| &record.parts).find(|(id, ..)| *id == entry.id);
            if let Some((_, repo, number)) = part {
                passed.push((entry.account, repo.to_ascii_lowercase(), *number));
                continue;
            }
            if let Ok(Action::Edit { repo, number, .. }) = serde_json::from_str(&entry.action)
                && !passed.contains(&(entry.account, repo.to_ascii_lowercase(), number))
            {
                overtakes = Some(at);
            }
            break;
        }
        (!waiting.is_empty()).then(|| waiting.swap_remove(overtakes.unwrap_or(0)))
    }

    /// Oxel stopped in the middle of these. All of them may be sent twice.
    pub(crate) fn resume_bulks(&self) {
        for account in self.store.accounts().unwrap_or_default() {
            let Ok(records) = records(&self.store, account.id) else { continue };
            let entries = self.store.outbox(Some(account.id)).unwrap_or_default();
            for entry in entries.iter().filter(|e| e.state != OutboxState::Failed && has(&records, e.id)) {
                let _ = self.release_bulk(account.id, entry.id);
            }
        }
    }
}

/// Puts a change into the lists that show the item.
fn in_lists(account: u64, store: &Store, repo: &str, number: u64, edit: &Edit) -> store::Result<()> {
    let mut pages = Pages::saved(account, store);
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let id = number.to_string();
    let ours = |key: &str| {
        let variables = key.split_once(":{").and_then(|(_, rest)| serde_json::from_str(&format!("{{{rest}")).ok());
        variables.is_some_and(|v: Value| {
            let is = |field: &str, wanted: &str| v[field].as_str().is_some_and(|s| s.eq_ignore_ascii_case(wanted));
            (is("owner", owner) && is("name", name))
                // The list of a milestone only has the search.
                || v["text"].as_str().is_some_and(|text| text.starts_with(&format!("repo:{repo} ")))
        })
    };
    let milestone = match edit {
        Edit::Milestone { number: Some(wanted) } => store
            .list::<Value>(account, &editing::milestones(repo).key())?
            .and_then(|list| list.into_iter().find(|m| m["number"] == *wanted)),
        _ => None,
    };
    let labels: Vec<Value> = store.list(account, &editing::labels(repo).key())?.unwrap_or_default();
    let people: Vec<Value> = store.list(account, &editing::assignees(repo).key())?.unwrap_or_default();
    let pick = |from: &[Value], field: &str, wanted: &str| {
        let same = |v: &&Value| v[field].as_str().is_some_and(|s| s.eq_ignore_ascii_case(wanted));
        from.iter().find(same).cloned()
    };
    let merge = |list: &mut Value, field: &str, add: &[String], remove: &[String], new: &dyn Fn(&str) -> Value| {
        if !list.is_array() {
            *list = json!([]);
        }
        let Some(list) = list.as_array_mut() else { return };
        let is = |v: &Value, name: &String| v[field].as_str().is_some_and(|s| s.eq_ignore_ascii_case(name));
        list.retain(|v| !remove.iter().any(|name| is(v, name)));
        for name in add {
            if !list.iter().any(|v| is(v, name)) {
                list.push(new(name));
            }
        }
    };
    let label = |name: &str| {
        let known = pick(&labels, "name", name);
        json!({ "name": name, "color": known.map_or(json!("ededed"), |l| l["color"].clone()) })
    };
    for prefix in ["graphql:RepoIssues:", "graphql:RepoPulls:", "graphql:MilestoneItems:"] {
        pages.patch_about(prefix, &id, ours, |doc| {
            let nodes = doc.pointer_mut("/list/nodes").and_then(Value::as_array_mut);
            for item in nodes.into_iter().flatten().filter(|item| item["number"] == number) {
                match edit {
                    Edit::State { open, reason } => {
                        item["state"] = json!(if *open { "OPEN" } else { "CLOSED" });
                        item["stateReason"] = json!(reason.as_ref().filter(|_| !open).map(|r| r.to_uppercase()));
                    }
                    Edit::Relabel { add, remove } => {
                        merge(&mut item["labels"]["nodes"], "name", add, remove, &label);
                    }
                    Edit::Assignees { add, remove } => {
                        merge(&mut item["assignees"]["nodes"], "login", add, remove, &|login| {
                            let known = pick(&people, "login", login);
                            json!({ "login": login, "avatarUrl": known.map_or(json!(""), |u| u["avatar_url"].clone()) })
                        });
                    }
                    Edit::Milestone { number } => {
                        item["milestone"] = match (number, &milestone) {
                            (Some(n), Some(m)) => json!({ "number": n, "title": m["title"] }),
                            _ => Value::Null,
                        };
                    }
                    _ => {}
                }
            }
        })?;
    }
    let here = format!("/repos/{repo}");
    pages.patch_about(
        "/search/issues?",
        &id,
        |_| true,
        |doc| {
            for item in doc["items"].as_array_mut().into_iter().flatten() {
                let same = item["number"] == number
                    && item["repository_url"]
                        .as_str()
                        .is_some_and(|url| url.to_ascii_lowercase().ends_with(&here.to_ascii_lowercase()));
                if !same {
                    continue;
                }
                match edit {
                    Edit::State { open, reason } => {
                        item["state"] = json!(if *open { "open" } else { "closed" });
                        item["state_reason"] = json!(reason.as_ref().filter(|_| !open));
                    }
                    Edit::Relabel { add, remove } => merge(&mut item["labels"], "name", add, remove, &label),
                    Edit::Assignees { add, remove } => {
                        merge(&mut item["assignees"], "login", add, remove, &|login| {
                            pick(&people, "login", login).unwrap_or_else(|| json!({ "login": login }))
                        });
                    }
                    Edit::Milestone { .. } => item["milestone"] = milestone.clone().unwrap_or(Value::Null),
                    _ => {}
                }
            }
        },
    )
}
