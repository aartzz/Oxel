//! Search across all branches in the History tab.

use std::{sync::Arc, time::Duration};

use git::{Commit, GitError, HistorySearch, InChanges, Repo, SearchEnd, Stop};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, color};

use super::LocalPage;
use crate::bits::{hstack, vstack};

const MOST: usize = 500;
const FIELDS: [(&str, f32); 6] = [
    ("Words in messages", 200.),
    ("Person", 150.),
    ("From (YYYY-MM-DD)", 165.),
    ("Until (YYYY-MM-DD)", 165.),
    ("File or folder", 180.),
    ("Text in the changes", 190.),
];

pub(super) struct Running(Stop);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[derive(Default)]
pub(super) struct Results {
    pub running: Option<Running>,
    pub found: usize,
    pub end: Option<Result<SearchEnd, String>>,
}

pub(super) enum Query {
    Search(HistorySearch),
    File(String, Option<(usize, usize)>),
}

pub(super) struct Find {
    inputs: [Entity<InputState>; 6],
    lines: bool,
    results: Results,
    debounce: Option<Task<()>>,
    /// The search that the list shows or waits for.
    asked: Option<HistorySearch>,
    _subscriptions: Vec<Subscription>,
}

fn search([words, person, since, until, path, text]: [&str; 6], lines: bool) -> HistorySearch {
    HistorySearch {
        words: words.into(),
        person: person.trim().into(),
        since: since.trim().into(),
        until: until.trim().into(),
        path: path.trim().into(),
        changes: (!text.trim().is_empty())
            .then(|| if lines { InChanges::Lines(text.into()) } else { InChanges::Count(text.into()) }),
        all: true,
    }
}

fn feed(
    repo: &Repo,
    query: &Query,
    most: usize,
    stop: &Stop,
    tx: async_channel::Sender<Commit>,
) -> git::Result<SearchEnd> {
    let mut found = |commit| {
        if tx.send_blocking(commit).is_err() {
            stop.stop();
        }
    };
    match query {
        Query::Search(q) => repo.search_history(q, most, stop, &mut found),
        Query::File(path, lines) => repo.file_history(path, *lines, most, stop, &mut found),
    }
}

pub(super) fn status(found: usize, end: Option<&Result<SearchEnd, String>>) -> String {
    let noun = if found == 1 { "commit" } else { "commits" };
    match end {
        // The list may still show what was there before.
        None if found == 0 => "Searching…".into(),
        None => format!("Searching… {found} found"),
        Some(Ok(SearchEnd::Complete)) => format!("{found} {noun} found"),
        Some(Ok(SearchEnd::Stopped)) => format!("Stopped. {found} {noun} found so far."),
        Some(Ok(SearchEnd::Limit)) => {
            format!("The first {MOST} commits are shown. There are more: narrow the search to see them.")
        }
        Some(Err(message)) => message.clone(),
    }
}

impl Find {
    pub(super) fn reset(&mut self) {
        self.results = Results::default();
        self.debounce = None;
    }

    pub(super) fn searching(&self) -> bool {
        self.results.running.is_some()
    }

    pub(super) fn query(&self, cx: &App) -> HistorySearch {
        let values = self.inputs.each_ref().map(|i| i.read(cx).value());
        search(values.each_ref().map(|s| s.as_ref()), self.lines)
    }

    pub(super) fn render(&self, cx: &Context<LocalPage>) -> impl IntoElement {
        let p = cx.palette();
        let fields =
            self.inputs.iter().zip(FIELDS).map(|(input, (label, width))| {
                div().flex_none().w(px(width)).child(Input::new(input).aria_label(label))
            });
        let row = hstack(8.)
            .w_full()
            .flex_wrap()
            .children(fields)
            .when(!self.inputs[5].read(cx).value().trim().is_empty(), |row| {
                row.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("In the changes")).children(
                    [(false, "Added or removed"), (true, "In changed lines")].map(|(lines, label)| {
                        Button::new(label).small().label(label).when(self.lines == lines, |b| b.primary()).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(find) = &mut this.history.find
                                    && find.lines != lines
                                {
                                    find.lines = lines;
                                    this.reload_history(cx);
                                }
                            }),
                        )
                    }),
                )
            })
            .when(self.searching(), |row| {
                row.child(Button::new("hist-find-stop").small().label("Stop").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.stop_find(cx);
                    },
                )))
            })
            .child(
                Button::new("hist-find-close")
                    .small()
                    .label("Close")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        vstack(6.).w_full().child(row).when(self.searching() || self.results.end.is_some(), |d| {
            let danger = matches!(self.results.end, Some(Err(_)));
            d.child(
                div()
                    .text_size(px(12.))
                    .text_color(color(if danger { p.fg_danger } else { p.fg_muted }))
                    .child(status(self.results.found, self.results.end.as_ref())),
            )
        })
    }
}

impl LocalPage {
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file = self.history.file.take().is_some();
        let words = self.history.filter.read(cx).value();
        let inputs = std::array::from_fn(|i| {
            let value = if i == 0 { words.to_string() } else { String::new() };
            cx.new(|cx| InputState::new(window, cx).placeholder(FIELDS[i].0).default_value(value))
        });
        inputs[0].update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = inputs
            .iter()
            .map(|input| {
                cx.subscribe(input, |this, _, event: &InputEvent, cx| match event {
                    InputEvent::Change => this.find_changed(cx),
                    InputEvent::PressEnter { .. } => this.reload_history(cx),
                    _ => {}
                })
            })
            .collect();
        self.history.find = Some(Find {
            inputs,
            lines: false,
            results: Results::default(),
            debounce: None,
            asked: None,
            _subscriptions: subscriptions,
        });
        if file || !words.trim().is_empty() {
            self.reload_history(cx);
        }
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history.file = None;
        self.history.find = None;
        self.reload_history(cx);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn find_changed(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.history.find else { return };
        find.reset();
        self.history.seq += 1;
        self.history.loading = false;
        self.history.has_more = false;
        find.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |this, cx| this.reload_history(cx));
        }));
        cx.notify();
    }

    pub(super) fn start_find(&mut self, repo: Arc<Repo>, query: HistorySearch, cx: &mut Context<Self>) {
        let Some(find) = &mut self.history.find else { return };
        // Keep the selection when a branch moves.
        let again = find.asked.replace(query.clone()).as_ref() == Some(&query);
        let chosen = self.selected_oid().filter(|_| again);
        self.start_log(repo, Query::Search(query), chosen, cx);
    }

    pub(super) fn selected_oid(&self) -> Option<String> {
        self.history.selected.and_then(|i| self.history.commits.get(i)).map(|c| c.oid.clone())
    }

    fn results(&mut self) -> Option<&mut Results> {
        if let Some(file) = &mut self.history.file {
            return Some(&mut file.results);
        }
        self.history.find.as_mut().map(|find| &mut find.results)
    }

    pub(super) fn stop_find(&mut self, cx: &mut Context<Self>) {
        if let Some(results) = self.results() {
            results.running = None;
            results.end = Some(Ok(SearchEnd::Stopped));
            self.history.loading = false;
            cx.notify();
        }
    }

    pub(super) fn start_log(
        &mut self,
        repo: Arc<Repo>,
        query: Query,
        mut chosen: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(results) = self.results() else { return };
        let stop = Stop::default();
        *results = Results { running: Some(Running(stop.clone())), ..Results::default() };
        self.history.has_more = false;
        self.history.loading = true;
        self.history.loaded_once = true;
        let seq = self.history.seq;
        cx.notify();

        let (tx, rx) = async_channel::bounded(64);
        let work = cx.background_spawn(async move { feed(&repo, &query, MOST, &stop, tx) });
        cx.spawn(async move |this, cx| {
            let mut first = true;
            while let Ok(commit) = rx.recv().await {
                let mut batch = vec![commit];
                while batch.len() < 64 {
                    let Ok(next) = rx.try_recv() else { break };
                    batch.push(next);
                }
                if this
                    .update(cx, |this, cx| {
                        if this.history.seq != seq {
                            return false;
                        }
                        if first {
                            this.clear_find_results(cx);
                            first = false;
                        }
                        this.history.commits.extend(batch);
                        let count = this.history.commits.len();
                        if let Some(results) = this.results() {
                            results.found = count;
                        }
                        // Another selection by now is the user's.
                        let untouched = matches!(this.history.selected, None | Some(0));
                        let back = this.history.commits.iter().position(|c| Some(&c.oid) == chosen.as_ref());
                        if back.is_some() {
                            chosen = None;
                        }
                        if let Some(ix) = back.filter(|_| untouched).or(this.history.selected.is_none().then_some(0)) {
                            this.history.selected = Some(ix);
                            this.history.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                            this.load_commit_detail(ix, cx);
                        }
                        this.read_signatures(cx);
                        cx.notify();
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    return;
                }
            }
            // The sender is gone and all its commits have been shown.
            let end = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.history.seq != seq {
                    return;
                }
                if first {
                    this.clear_find_results(cx);
                }
                this.history.loading = false;
                let Some(find) = this.results() else { return };
                if find.running.take().is_some() {
                    match end {
                        Ok(end) => find.end = Some(Ok(end)),
                        Err(GitError::InvalidInput(message)) => find.end = Some(Err(message)),
                        Err(err) => this.set_git_error(err, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn clear_find_results(&mut self, cx: &mut Context<Self>) {
        self.history.commits.clear();
        self.history.graph.clear();
        self.clear_history_detail(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{HistorySearch, InChanges, MOST, Query, Repo, Running, SearchEnd, Stop, feed, search, status};
    use std::{process::Command, thread};

    #[test]
    fn dropping_running_stops_git() {
        let stop = Stop::default();
        let running = Running(stop.clone());
        assert!(!stop.is_asked());
        drop(running);
        assert!(stop.is_asked());
    }

    #[test]
    fn search_fields() {
        assert!(search([""; 6], false).is_empty());
        assert!(search(["  "; 6], true).is_empty());
        let values = ["fix bug", " Ada ", " 2025-01-01 ", " 2025-12-31 ", " src ", " a "];
        assert_eq!(
            search(values, false),
            HistorySearch {
                words: "fix bug".into(),
                person: "Ada".into(),
                since: "2025-01-01".into(),
                until: "2025-12-31".into(),
                path: "src".into(),
                changes: Some(InChanges::Count(" a ".into())),
                all: true,
            }
        );
        assert_eq!(search(values, true).changes, Some(InChanges::Lines(" a ".into())));
    }

    #[test]
    fn status_line() {
        assert_eq!(status(0, None), "Searching…");
        assert_eq!(status(12, None), "Searching… 12 found");
        assert_eq!(status(12, Some(&Ok(SearchEnd::Complete))), "12 commits found");
        assert_eq!(status(1, Some(&Ok(SearchEnd::Complete))), "1 commit found");
        assert_eq!(status(12, Some(&Ok(SearchEnd::Stopped))), "Stopped. 12 commits found so far.");
        assert_eq!(
            status(500, Some(&Ok(SearchEnd::Limit))),
            "The first 500 commits are shown. There are more: narrow the search to see them."
        );
        assert_eq!(status(0, Some(&Err("Invalid date".into()))), "Invalid date");
    }

    #[test]
    fn commits_before_end() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir.path())
                .args(["-c", "user.name=Ada", "-c", "user.email=ada@example.org", "-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-qb", "main"]);
        for subject in ["first", "second", "third"] {
            git(&["commit", "--allow-empty", "-qm", subject]);
        }
        let repo = Repo::open(dir.path()).unwrap();
        let query = Query::Search(search(["", "Ada", "", "", "", ""], false));
        for (most, expected, end) in [
            (MOST, vec!["third", "second", "first"], SearchEnd::Complete),
            (2, vec!["third", "second"], SearchEnd::Limit),
        ] {
            thread::scope(|scope| {
                let (tx, rx) = async_channel::bounded(1);
                let worker = scope.spawn(|| feed(&repo, &query, most, &Stop::default(), tx));
                let mut subjects = vec![];
                while let Ok(commit) = rx.recv_blocking() {
                    subjects.push(commit.subject);
                }
                assert_eq!(subjects, expected);
                assert_eq!(worker.join().unwrap().unwrap(), end);
            });
        }
        let (tx, rx) = async_channel::bounded(1);
        drop(rx);
        assert_eq!(feed(&repo, &query, MOST, &Stop::default(), tx).unwrap(), SearchEnd::Stopped);
    }
}
