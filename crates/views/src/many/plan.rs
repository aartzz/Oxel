//! What a change to many issues and pull requests sends, and what it leaves out.

use sync::{Action, Edit, bulk::BulkItem};

/// A chosen row, as the list shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub repo: String,
    pub number: u64,
    pub pull: bool,
    pub open: bool,
    pub merged: bool,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub milestone: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    /// The reason is `completed` or `not_planned`. Pull requests have none.
    Close(&'static str),
    Reopen,
    Labels {
        add: Vec<String>,
        remove: Vec<String>,
    },
    /// Its number and title. `None` takes it away.
    Milestone(Option<(u64, String)>),
    Assign {
        add: Vec<String>,
        remove: Vec<String>,
    },
    Read,
    Subscribe(bool),
}

#[derive(Default)]
pub struct Plan {
    pub items: Vec<BulkItem>,
    /// Have it already.
    pub same: usize,
    /// Merged pull requests, which can't be opened again.
    pub merged: usize,
    /// Where the user may not change this, and how many are chosen there.
    pub refused: Vec<(String, usize)>,
    /// Where that isn't known yet. Nothing may be sent before it is.
    pub unknown: Vec<String>,
}

fn has(list: &[String], name: &str) -> bool {
    list.iter().any(|one| one.eq_ignore_ascii_case(name))
}

/// `may_write` answers for a repository, `None` while nobody knows. `unread` finds the unread notification of an item.
pub fn plan(
    wish: &Wish,
    targets: &[Target],
    may_write: impl Fn(&str) -> Option<bool>,
    unread: impl Fn(&str, u64) -> Option<String>,
) -> Plan {
    let mut plan = Plan::default();
    for target in targets {
        let Target { repo, number, .. } = target;
        if !matches!(wish, Wish::Read | Wish::Subscribe(_)) {
            match may_write(repo) {
                Some(true) => {}
                Some(false) => {
                    match plan.refused.iter_mut().find(|(name, _)| name.eq_ignore_ascii_case(repo)) {
                        Some((_, count)) => *count += 1,
                        None => plan.refused.push((repo.clone(), 1)),
                    }
                    continue;
                }
                None => {
                    if !has(&plan.unknown, repo) {
                        plan.unknown.push(repo.clone());
                    }
                    continue;
                }
            }
        }
        // Only what an item doesn't have yet, so that nothing is sent for nothing.
        let changes = |add: &[String], remove: &[String], now: &[String]| {
            let add: Vec<_> = add.iter().filter(|name| !has(now, name)).cloned().collect();
            let remove: Vec<_> = remove.iter().filter(|name| has(now, name)).cloned().collect();
            (!add.is_empty() || !remove.is_empty()).then_some((add, remove))
        };
        let edit = match wish {
            Wish::Read => {
                match unread(repo, *number) {
                    Some(thread) => {
                        let action = Action::MarkRead { thread };
                        plan.items.push(BulkItem { repo: repo.clone(), number: *number, action });
                    }
                    None => plan.same += 1,
                }
                continue;
            }
            Wish::Reopen if target.merged => {
                plan.merged += 1;
                continue;
            }
            Wish::Close(reason) => {
                target.open.then(|| Edit::State { open: false, reason: (!target.pull).then(|| (*reason).to_string()) })
            }
            Wish::Reopen => (!target.open).then_some(Edit::State { open: true, reason: None }),
            Wish::Labels { add, remove } => {
                changes(add, remove, &target.labels).map(|(add, remove)| Edit::Relabel { add, remove })
            }
            Wish::Assign { add, remove } => {
                changes(add, remove, &target.assignees).map(|(add, remove)| Edit::Assignees { add, remove })
            }
            Wish::Milestone(to) => {
                let number = to.as_ref().map(|(number, _)| *number);
                (target.milestone != number).then_some(Edit::Milestone { number })
            }
            Wish::Subscribe(subscribed) => Some(Edit::Subscribe { subscribed: *subscribed }),
        };
        match edit {
            Some(edit) => {
                let action = Action::edit(repo, *number, edit);
                plan.items.push(BulkItem { repo: repo.clone(), number: *number, action });
            }
            None => plan.same += 1,
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn target(repo: &str, number: u64) -> Target {
        Target { repo: repo.into(), number, open: true, labels: vec!["Bug".into()], ..Default::default() }
    }

    fn edits(plan: &Plan) -> Vec<(u64, Edit)> {
        let edit = |item: &BulkItem| match &item.action {
            Action::Edit { edit, .. } => (item.number, edit.clone()),
            other => panic!("{other:?}"),
        };
        plan.items.iter().map(edit).collect()
    }

    #[test]
    fn closing_leaves_out_what_is_closed_and_where_one_may_not_write() {
        let pull = Target { pull: true, ..target("a/b", 2) };
        let closed = Target { open: false, ..target("a/b", 3) };
        let all = [target("a/b", 1), pull, closed, target("c/d", 4), target("C/D", 5), target("e/f", 6)];
        let rights = |repo: &str| match repo {
            "a/b" => Some(true),
            "e/f" => None,
            _ => Some(false),
        };
        let plan = plan(&Wish::Close("completed"), &all, rights, |_, _| None);
        let close = |reason: Option<&str>| Edit::State { open: false, reason: reason.map(String::from) };
        assert_eq!(edits(&plan), [(1, close(Some("completed"))), (2, close(None))]);
        assert_eq!(plan.same, 1);
        assert_eq!(plan.refused, [("c/d".to_string(), 2)]);
        assert_eq!(plan.unknown, ["e/f"]);
    }

    #[test]
    fn labels_are_sent_only_where_they_change_something() {
        let other = Target { labels: vec!["docs".into()], ..target("a/b", 2) };
        let wish = Wish::Labels { add: vec!["bug".into()], remove: vec!["docs".into()] };
        let plan = plan(&wish, &[target("a/b", 1), other], |_| Some(true), |_, _| None);
        assert_eq!(edits(&plan), [(2, Edit::Relabel { add: vec!["bug".into()], remove: vec!["docs".into()] })]);
        assert_eq!(plan.same, 1);
    }

    #[test]
    fn a_merged_pull_request_stays_merged() {
        let merged = Target { pull: true, open: false, merged: true, ..target("a/b", 1) };
        let plan = plan(&Wish::Reopen, &[merged], |_| Some(true), |_, _| None);
        assert!(plan.items.is_empty() && plan.merged == 1);
    }

    #[test]
    fn reading_and_subscribing_need_no_rights() {
        let all = [target("a/b", 1), target("a/b", 2)];
        let unread = |_: &str, number: u64| (number == 2).then(|| "77".to_string());
        let read = plan(&Wish::Read, &all, |_| Some(false), unread);
        assert_eq!((read.items.len(), read.same), (1, 1));
        assert!(matches!(&read.items[0].action, Action::MarkRead { thread } if thread == "77"));
        assert_eq!(plan(&Wish::Subscribe(true), &all, |_| None, unread).items.len(), 2);
    }
}
