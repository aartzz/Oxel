//! The moment between a notification and its page, when GitHub only said what it is about.

use github::actions::WorkflowRuns;
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::Change;
use sync::{Priority, Want, notices, notices::RunNotice};
use ui::{ActiveLook, Octicon, Spinner, color, time};

use crate::{How, Page, Route, hub};

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Sought {
    /// By its title.
    Discussion(String),
    /// By its number, which addresses don't have.
    Release(u64),
    /// By the notification's title and its time.
    Run { title: String, at: String },
}

/// A run's notification comes within minutes of its end.
const SOON: i64 = 10 * 60;

impl Sought {
    fn want(&self, repo: &str) -> Option<Want> {
        Some(match self {
            Self::Discussion(title) => notices::discussion(repo, title),
            Self::Release(id) => notices::release(repo, *id),
            Self::Run { title, .. } => RunNotice::read(title)?.want(repo),
        })
    }

    /// The page, if there is no doubt which one it is.
    fn find(&self, repo: &str, answer: &Value) -> Option<Route> {
        let repo = repo.to_string();
        match self {
            Self::Discussion(title) => {
                let number = notices::the_discussion(answer, &repo, title)?;
                Some(Route::Discussion { repo, number })
            }
            Self::Release(_) => Some(Route::Release { repo, tag: answer["tag_name"].as_str()?.into() }),
            Self::Run { title, at } => {
                let (about, at) = (RunNotice::read(title)?, time::parse(at)?);
                let runs = WorkflowRuns::deserialize(answer).ok()?.workflow_runs;
                let mut fitting = runs.iter().filter(|r| {
                    r.name == about.workflow && time::parse(&r.updated_at).is_some_and(|end| (at - end).abs() <= SOON)
                });
                let id = fitting.next()?.id;
                let only = fitting.next().is_none();
                only.then_some(Route::Run { repo, id, attempt: None, job: None })
            }
        }
    }

    /// Where the user can look, if it isn't clear. `several` fit when the answer has some.
    pub fn list(&self, repo: &str, answer: Option<&Value>) -> Route {
        let repo = repo.to_string();
        match self {
            Self::Discussion(title) => {
                let several = answer.is_some_and(|a| a["search"]["discussionCount"].as_u64().unwrap_or(0) > 0);
                let words = title.replace([':', '"'], " ");
                let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
                let query = if several { words } else { String::new() };
                Route::Discussions { repo, category: String::new(), query }
            }
            Self::Release(_) => Route::Releases(repo),
            Self::Run { title, .. } => {
                let query = match RunNotice::read(title) {
                    Some(run) => format!("branch:{} is:{}", run.branch, run.end),
                    // "ada requested your review to deploy to an environment"
                    None if title.contains("review to deploy") => "is:waiting".into(),
                    None => String::new(),
                };
                Route::Actions { repo, workflow: String::new(), query }
            }
        }
    }
}

pub struct SeekPage {
    account: u64,
    repo: String,
    sought: Sought,
    want: Option<Want>,
    /// It went on to the page.
    done: bool,
    focus: FocusHandle,
}

impl SeekPage {
    pub fn new(account: u64, repo: String, sought: Sought, cx: &mut Context<Self>) -> Self {
        let want = sought.want(&repo);
        if let Some(want) = &want {
            hub(cx).read(cx).engine.want(account, want.clone(), Priority::Now, 30);
        }
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.key().as_ref() == Some(key) => cx.notify(),
            Change::Status(_) => cx.notify(),
            _ => {}
        })
        .detach();
        Self { account, repo, sought, want, done: false, focus: cx.focus_handle() }
    }

    fn key(&self) -> Option<String> {
        self.want.as_ref().map(Want::key)
    }

    /// Where to go, once that is known.
    fn answer(&self, cx: &App) -> Option<Route> {
        let Some(want) = &self.want else { return Some(self.sought.list(&self.repo, None)) };
        let hub = hub(cx).read(cx);
        let saved = hub.saved::<Value>(self.account, want);
        if let Some(route) = saved.as_ref().and_then(|answer| self.sought.find(&self.repo, answer)) {
            return Some(route);
        }
        let state = hub.engine.page_state(self.account, &want.key());
        // An older answer may not have it yet.
        let settled = !state.loading && (saved.is_some() || state.error.is_some());
        settled.then(|| self.sought.list(&self.repo, saved.as_deref()))
    }
}

impl Focusable for SeekPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SeekPage {
    fn title(&self, _: &App) -> SharedString {
        self.sought.list(&self.repo, None).title().into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.sought.list(&self.repo, None).icon(), cx.palette().fg_muted)
    }
}

impl Render for SeekPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only a tab in front is drawn, so this never replaces another one.
        if !self.done
            && let Some(route) = self.answer(cx)
        {
            self.done = true;
            let account = self.account;
            cx.defer_in(window, move |_, _, cx| {
                hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Replace, account, route, cx));
            });
        }
        div()
            .id("seek")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .justify_center()
            .pt(px(80.))
            .bg(color(cx.palette().bg_default))
            .child(Spinner::new())
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_run_is_found_only_without_doubt() {
        let run = |id: u64, name: &str, at: &str| json!({ "id": id, "name": name, "updated_at": at });
        let title = "CI workflow run failed for main branch".to_string();
        let sought = Sought::Run { title, at: "2026-12-20T10:01:00Z".into() };
        let find = |runs: Vec<Value>| sought.find("o/r", &json!({ "total_count": runs.len(), "workflow_runs": runs }));
        let right = || run(7, "CI", "2026-12-20T10:00:30Z");
        let others = [run(6, "CI", "2026-12-20T08:00:00Z"), run(8, "Docs", "2026-12-20T10:00:30Z")];
        let seven = Route::Run { repo: "o/r".into(), id: 7, attempt: None, job: None };
        assert_eq!(find([vec![right()], others.to_vec()].concat()), Some(seven));
        assert_eq!(find(vec![right(), run(9, "CI", "2026-12-20T10:00:50Z")]), None);
        assert_eq!(find(others.to_vec()), None);
        let query = "branch:main is:failure".into();
        let list = Route::Actions { repo: "o/r".into(), workflow: String::new(), query };
        assert_eq!(sought.list("o/r", None), list);
    }
}
