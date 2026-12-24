//! Security alerts across all active repositories that the user administers.

use std::{collections::HashSet, ops::Range, rc::Rc};

use github::{
    models::Repository,
    security::{CodeAlert, DependabotAlert, SecretAlert, severity_rank},
};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority, profile,
    security::{self as wants, AlertKind},
};
use ui::{ActiveLook, Button, Octicon, Scrollbar, Selectable, color, time};

use super::{list_is_off, severity_tag};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, leads_to, list_box, page_column, strong, vstack},
    code::Refresh,
    hub,
    repos::small_note,
    route::SecurityTab,
};

const MAX_REPOS: usize = 50;
const FRESH: u64 = 3600;
const ROW: f32 = 60.;

/// One open alert from any administered repository.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AlertRow {
    repo: String,
    kind: AlertKind,
    number: u64,
    severity: String,
    title: String,
    created_at: String,
}

/// Picks up to 50 non-archived repositories the user administers, most recently pushed first.
fn pick_admin_repos(repos: &[Repository]) -> Vec<String> {
    let mut mine: Vec<&Repository> = repos.iter().filter(|r| r.permissions.admin && !r.archived).collect();
    mine.sort_by(|a, b| {
        let da = a.pushed_at.as_deref().or(a.updated_at.as_deref()).unwrap_or("");
        let db = b.pushed_at.as_deref().or(b.updated_at.as_deref()).unwrap_or("");
        db.cmp(da).then_with(|| a.full_name.cmp(&b.full_name))
    });
    mine.into_iter().take(MAX_REPOS).map(|r| r.full_name.clone()).collect()
}

/// Sorts alerts by severity (highest first), then newest first.
fn sort_rows(rows: &mut [AlertRow]) {
    rows.sort_by(|a, b| {
        severity_rank(&b.severity)
            .cmp(&severity_rank(&a.severity))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.number.cmp(&a.number))
    });
}

pub struct MyAlertsPage {
    account: u64,
    repos: Vec<String>,
    asked: HashSet<String>,
    filter: Option<AlertKind>,
    rows: Rc<Vec<AlertRow>>,
    shown: Rc<Vec<AlertRow>>,
    repos_read: usize,
    repos_off: usize,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl MyAlertsPage {
    pub fn new(account: u64, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            let Change::Page(acc, key) = change else { return };
            if *acc != this.account {
                return;
            }
            if *key == profile::my_repos().key() {
                this.sync_repos(FRESH, cx);
                this.reload(cx);
                cx.notify();
            } else if key.starts_with("/repos/") && key.contains("/alerts") {
                this.reload(cx);
                cx.notify();
            }
        })
        .detach();

        let mut this = Self {
            account,
            repos: Vec::new(),
            asked: HashSet::new(),
            filter: None,
            rows: Rc::default(),
            shown: Rc::default(),
            repos_read: 0,
            repos_off: 0,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        hub(cx).read(cx).engine.want(account, profile::my_repos(), Priority::Now, FRESH);
        this.sync_repos(FRESH, cx);
        this.reload(cx);
        this
    }

    /// Refreshes the repository list and asks for alerts on any repositories not yet requested.
    fn sync_repos(&mut self, max_age: u64, cx: &App) {
        let hub_now = hub(cx).read(cx);
        let Some(all) = hub_now.my_repos(self.account) else { return };
        self.repos = pick_admin_repos(&all);
        for repo in &self.repos {
            if max_age == 0 || self.asked.insert(repo.clone()) {
                for kind in AlertKind::ALL {
                    let want = wants::alerts(repo, kind, true);
                    // A feature that is off fails each time, and nothing is saved that would be fresh.
                    if max_age == 0 || hub_now.engine.page_state(self.account, &want.key()).error.is_none() {
                        hub_now.engine.want(self.account, want, Priority::Background, max_age);
                    }
                }
            }
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.asked.clear();
        hub(cx).read(cx).engine.want(self.account, profile::my_repos(), Priority::Now, 0);
        self.sync_repos(0, cx);
        self.reload(cx);
        cx.notify();
    }

    fn reload(&mut self, cx: &App) {
        let hub_now = hub(cx).read(cx);
        let mut rows = Vec::new();
        let mut repos_read = 0usize;
        let mut repos_off = 0usize;

        for repo in &self.repos {
            let mut kinds_done = 0usize;
            let mut kinds_off = 0usize;
            for kind in AlertKind::ALL {
                let want = wants::alerts(repo, kind, true);
                let found = match kind {
                    AlertKind::Dependabot => hub_now.saved::<Vec<DependabotAlert>>(self.account, &want).map(|list| {
                        for a in list.iter() {
                            let sev = if a.security_vulnerability.severity.is_empty() {
                                &a.security_advisory.severity
                            } else {
                                &a.security_vulnerability.severity
                            };
                            rows.push(AlertRow {
                                repo: repo.clone(),
                                kind,
                                number: a.number,
                                severity: sev.clone(),
                                title: a.security_advisory.summary.clone(),
                                created_at: a.created_at.clone(),
                            });
                        }
                    }),
                    AlertKind::Code => hub_now.saved::<Vec<CodeAlert>>(self.account, &want).map(|list| {
                        for a in list.iter() {
                            let title = if a.rule.description.is_empty() {
                                a.rule.id.clone()
                            } else {
                                a.rule.description.clone()
                            };
                            rows.push(AlertRow {
                                repo: repo.clone(),
                                kind,
                                number: a.number,
                                severity: a.level().into(),
                                title,
                                created_at: a.created_at.clone(),
                            });
                        }
                    }),
                    AlertKind::Secret => hub_now.saved::<Vec<SecretAlert>>(self.account, &want).map(|list| {
                        for a in list.iter() {
                            let title = if a.secret_type_display_name.is_empty() {
                                a.secret_type.clone()
                            } else {
                                a.secret_type_display_name.clone()
                            };
                            rows.push(AlertRow {
                                repo: repo.clone(),
                                kind,
                                number: a.number,
                                severity: if a.validity == "active" { "critical".into() } else { String::new() },
                                title,
                                created_at: a.created_at.clone(),
                            });
                        }
                    }),
                };
                if found.is_some() {
                    kinds_done += 1;
                } else if let Some(err) = hub_now.engine.page_state(self.account, &want.key()).error {
                    kinds_done += 1;
                    if list_is_off(&err, true) {
                        kinds_off += 1;
                    }
                }
            }
            if kinds_done == AlertKind::ALL.len() {
                repos_read += 1;
            }
            if kinds_off == AlertKind::ALL.len() {
                repos_off += 1;
            }
        }

        sort_rows(&mut rows);
        self.repos_read = repos_read;
        self.repos_off = repos_off;
        self.rows = Rc::new(rows);
        self.apply_filter();
    }

    fn apply_filter(&mut self) {
        let filtered: Vec<AlertRow> = match self.filter {
            None => (*self.rows).clone(),
            Some(kind) => self.rows.iter().filter(|r| r.kind == kind).cloned().collect(),
        };
        self.shown = Rc::new(filtered);
    }

    fn set_filter(&mut self, filter: Option<AlertKind>, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.apply_filter();
            cx.notify();
        }
    }

    fn row(&self, index: usize, row: &AlertRow, now: i64, cx: &App) -> AnyElement {
        let p = cx.palette();
        let sev = (!row.severity.is_empty()).then(|| severity_tag(&row.severity, p));
        let kind_name = SecurityTab::of(row.kind).name();
        let age = time::ago(&row.created_at, now);
        let meta = if age.is_empty() {
            format!("{} · {kind_name}", row.repo)
        } else {
            format!("{} · {kind_name} · {age}", row.repo)
        };
        let el = hstack(10.)
            .id(("my-alert", index))
            .h(px(ROW))
            .w_full()
            .px(px(16.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .children(sev)
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(strong(row.title.clone()).min_w_0().truncate())
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(meta)),
            );
        leads_to(
            el.aria_label(format!("Open {} alert {} in {}", kind_name, row.number, row.repo)),
            self.account,
            Route::Alert { repo: row.repo.clone(), kind: row.kind, number: row.number },
        )
        .into_any_element()
    }
}

impl Focusable for MyAlertsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for MyAlertsPage {
    fn title(&self, _: &App) -> SharedString {
        "Security alerts".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Shield, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::MyAlerts)
    }
}

impl Render for MyAlertsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let total = self.repos.len();
        let status = if total == 0 {
            "No administered repositories found.".to_string()
        } else if self.repos_off > 0 {
            format!("Read {} of {} repositories ({} with alerts switched off).", self.repos_read, total, self.repos_off)
        } else {
            format!("Read {} of {} repositories.", self.repos_read, total)
        };

        let chip = |id: &'static str, label: &'static str, kind: Option<AlertKind>| {
            Button::new(id)
                .small()
                .label(label)
                .selected(self.filter == kind)
                .on_click(cx.listener(move |this, _, _, cx| this.set_filter(kind, cx)))
        };
        let bar = hstack(8.)
            .flex_wrap()
            .child(chip("my-alerts-all", "All", None))
            .child(chip("my-alerts-dep", "Dependabot", Some(AlertKind::Dependabot)))
            .child(chip("my-alerts-code", "Code scanning", Some(AlertKind::Code)))
            .child(chip("my-alerts-secret", "Secret scanning", Some(AlertKind::Secret)));

        let list: AnyElement = if self.shown.is_empty() {
            let msg = if self.repos_read < total { "Reading alerts..." } else { "No open alerts." };
            list_box(EMPTY_LIST, p)
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(p.fg_muted))
                .child(strong(msg))
                .into_any_element()
        } else {
            let (rows, now) = (self.shown.clone(), time::now());
            let count = rows.len();
            let drawn = uniform_list(
                "my-alerts-list",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    range.map(|i| this.row(i, &rows[i], now, cx)).collect()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full();
            list_box(count as f32 * ROW, p)
                .child(div().relative().flex_1().min_h_0().child(drawn).child(Scrollbar::vertical(&self.scroll)))
                .into_any_element()
        };

        let content = page_column(window)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(16.))
            .child(heading("Security alerts"))
            .child(small_note(status, cx))
            .child(bar)
            .child(list);

        div()
            .id("my-alerts-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::models::Permissions;

    use super::*;

    fn repo(name: &str, admin: bool, archived: bool, pushed: &str) -> Repository {
        Repository {
            full_name: name.into(),
            archived,
            pushed_at: Some(pushed.into()),
            permissions: Permissions { admin, ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn picks_only_active_admin_repos_newest_pushed_first() {
        let repos = vec![
            repo("acme/non-admin", false, false, "2026-12-20T00:00:00Z"),
            repo("acme/archived", true, true, "2026-12-22T00:00:00Z"),
            repo("acme/older", true, false, "2026-12-10T00:00:00Z"),
            repo("acme/newer", true, false, "2026-12-23T00:00:00Z"),
        ];
        assert_eq!(pick_admin_repos(&repos), vec!["acme/newer", "acme/older"]);
    }

    #[test]
    fn sorts_by_severity_then_newest() {
        let mut rows = vec![
            AlertRow {
                repo: "a/b".into(),
                kind: AlertKind::Code,
                number: 1,
                severity: "medium".into(),
                title: "m".into(),
                created_at: "2026-12-24T00:00:00Z".into(),
            },
            AlertRow {
                repo: "a/b".into(),
                kind: AlertKind::Dependabot,
                number: 2,
                severity: "critical".into(),
                title: "c1".into(),
                created_at: "2026-12-20T00:00:00Z".into(),
            },
            AlertRow {
                repo: "a/b".into(),
                kind: AlertKind::Secret,
                number: 3,
                severity: "critical".into(),
                title: "c2".into(),
                created_at: "2026-12-23T00:00:00Z".into(),
            },
        ];
        sort_rows(&mut rows);
        let nums: Vec<u64> = rows.iter().map(|r| r.number).collect();
        assert_eq!(nums, vec![3, 2, 1]);
    }
}
