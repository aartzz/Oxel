//! Recent activity in a repository: pull requests, issues, commits and releases.

use std::collections::{BTreeMap, HashSet};

use gpui_kit::{prelude::*, *};
use serde::Deserialize;
use sync::{Want, insights as wants};
use ui::{
    ActiveLook, Button, DropdownMenu, Octicon, Palette, PopupMenuItem,
    chart::{Chart, Data, Kind, Series, Tint},
    color, octicon, time,
};

use super::{Part, Tries, boxed, card, missing, scrolled, start};
use crate::{
    Route,
    bits::{grouped, hstack, leads_to, strong, vstack},
    cards::{self, Subject},
    hub,
    route::{InsightsTab, PERIODS},
};

const MAX_SHOWN: usize = 50;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PulseAnswer {
    merged: SearchGroup,
    proposed: SearchGroup,
    closed: SearchGroup,
    opened: SearchGroup,
    repository: Option<PulseRepo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SearchGroup {
    issue_count: u64,
    nodes: Vec<Option<PulseItem>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PulseItem {
    number: u64,
    title: String,
    created_at: Option<String>,
    closed_at: Option<String>,
    merged_at: Option<String>,
    author: Option<PulseActor>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PulseActor {
    login: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PulseRepo {
    releases: ReleaseNodes,
    default_branch_ref: Option<BranchRef>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ReleaseNodes {
    nodes: Vec<Option<PulseRelease>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PulseRelease {
    name: Option<String>,
    tag_name: String,
    published_at: Option<String>,
    author: Option<PulseActor>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct BranchRef {
    name: String,
    target: Option<CommitTarget>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct CommitTarget {
    history: CommitHistory,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CommitHistory {
    total_count: u64,
    nodes: Vec<Option<PulseCommit>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PulseCommit {
    additions: u64,
    deletions: u64,
    parents: Count,
    author: Option<CommitAuthor>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

impl PulseCommit {
    fn is_merge(&self) -> bool {
        self.parents.total_count > 1
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct CommitAuthor {
    name: Option<String>,
    user: Option<PulseActor>,
}

fn period_info(name: &str) -> (&'static str, i64, &'static str) {
    PERIODS.iter().copied().find(|(n, _, _)| *n == name).unwrap_or(("weekly", 7, "1 week"))
}

/// Where a period begins: a day, or for "24 hours" a moment. Whole hours, so that opening the page
/// again soon finds the saved answer.
fn since(days: i64, now: i64) -> String {
    let from = now - days * 86_400;
    if days > 1 {
        return time::iso_day(from);
    }
    format!("{}T{:02}:00:00Z", time::iso_day(from), from.rem_euclid(86_400) / 3600)
}

/// Who made the fetched commits and how many, busiest first. Without merges.
fn commits_by_author(commits: &[PulseCommit]) -> Vec<(String, u64)> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for commit in commits.iter().filter(|c| !c.is_merge()) {
        let who = commit
            .author
            .as_ref()
            .and_then(|a| {
                a.user
                    .as_ref()
                    .map(|u| u.login.as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| a.name.as_deref().filter(|s| !s.is_empty()))
            })
            .unwrap_or("Unknown");
        *counts.entry(who.to_string()).or_default() += 1;
    }
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked
}

/// Releases published since `day`, a day or a moment.
fn period_releases<'a>(releases: &'a [Option<PulseRelease>], day: &str) -> Vec<&'a PulseRelease> {
    releases.iter().flatten().filter(|r| r.published_at.as_deref().is_some_and(|at| at >= day)).collect()
}

/// Builds the summary sentence and bold byte ranges for `StyledText`.
/// GitHub only hands out the latest commits. What needs all of them is left out if some are missing.
fn commit_sentence(branch: &str, total: u64, commits: &[PulseCommit]) -> (String, Vec<std::ops::Range<usize>>) {
    let authors = commits_by_author(commits).len() as u64;
    let mut text = String::new();
    let mut bold = vec![];
    let mut push_bold = |text: &mut String, part: String| {
        let start = text.len();
        text.push_str(&part);
        bold.push(start..text.len());
    };
    let author_word = if authors == 1 { "author" } else { "authors" };
    let verb = if authors == 1 { "has" } else { "have" };
    let commit_word = |n: u64| if n == 1 { "commit" } else { "commits" };
    if total > commits.len() as u64 {
        push_bold(&mut text, format!("{} {}", grouped(total), commit_word(total)));
        text.push_str(&format!(" have been pushed to {branch}. The latest {} are from ", commits.len()));
        push_bold(&mut text, format!("{} {author_word}", grouped(authors)));
        text.push('.');
        return (text, bold);
    }
    let commits: Vec<&PulseCommit> = commits.iter().filter(|c| !c.is_merge()).collect();
    let count = commits.len() as u64;
    text.push_str("Excluding merges, ");
    push_bold(&mut text, format!("{} {author_word}", grouped(authors)));
    text.push_str(&format!(" {verb} pushed "));
    push_bold(&mut text, format!("{} {}", grouped(count), commit_word(count)));
    text.push_str(&format!(" to {branch}."));
    if count > 0 {
        let additions: u64 = commits.iter().map(|c| c.additions).sum();
        let deletions: u64 = commits.iter().map(|c| c.deletions).sum();
        let add_word = if additions == 1 { "addition" } else { "additions" };
        let del_word = if deletions == 1 { "deletion" } else { "deletions" };
        text.push_str(" There have been ");
        push_bold(&mut text, format!("{} {add_word}", grouped(additions)));
        text.push_str(" and ");
        push_bold(&mut text, format!("{} {del_word}", grouped(deletions)));
        text.push('.');
    }
    (text, bold)
}

fn author_chart_data(commits: &[PulseCommit]) -> Data {
    let ranked = commits_by_author(commits);
    Data {
        kind: Kind::Bars,
        name: "Commits by author".into(),
        axis: "Author".into(),
        labels: ranked.iter().map(|(who, _)| SharedString::from(who.clone())).collect(),
        series: vec![Series::new("commits", Tint::Accent, ranked.iter().map(|(_, n)| *n as f64).collect())],
    }
}

fn people_count(items: &[&PulseItem]) -> usize {
    let unique: HashSet<&str> =
        items.iter().filter_map(|i| i.author.as_ref().map(|a| a.login.as_str()).filter(|s| !s.is_empty())).collect();
    unique.len().max(usize::from(!items.is_empty()))
}

/// `people` wrote them, which isn't who merged or closed them. `None` if not all of them are known.
fn group_heading(count: u64, singular: &str, plural: &str, verb: &str, people: Option<usize>) -> String {
    let what = if count == 1 { singular } else { plural };
    let Some(people) = people else { return format!("{} {what} {verb}", grouped(count)) };
    let by = if matches!(verb, "merged" | "closed") { "from" } else { "by" };
    let who = if people == 1 { "person" } else { "people" };
    format!("{} {what} {verb} {by} {} {who}", grouped(count), grouped(people as u64))
}

fn bar(left: u64, right: u64, left_color: u32, right_color: u32, p: &Palette) -> Div {
    let total = left + right;
    let track = div().flex().w_full().h(px(8.)).rounded_full().overflow_hidden().bg(color(p.bg_neutral_muted));
    if total == 0 {
        return track;
    }
    let left_part = left as f32 / total as f32;
    let right_part = right as f32 / total as f32;
    track
        .when(left > 0, |d| d.child(div().h_full().w(relative(left_part)).bg(color(left_color))))
        .when(right > 0, |d| d.child(div().h_full().w(relative(right_part)).bg(color(right_color))))
}

pub struct Pulse {
    account: u64,
    repo: String,
    period: &'static str,
    words: &'static str,
    day: String,
    today: String,
    answer: Option<PulseAnswer>,
    commits_chart: Entity<Chart>,
    tries: Tries,
}

impl Pulse {
    pub fn new(account: u64, repo: String, period: String, cx: &mut Context<Self>) -> Self {
        let (period, days, words) = period_info(&period);
        let now = time::now();
        let day = since(days, now);
        let today = time::iso_day(now);
        let commits_chart = cx.new(|cx| Chart::new(Data::default(), cx).height(180.));
        let mut this =
            Self { account, repo, period, words, day, today, answer: None, commits_chart, tries: Tries::new() };
        start(&mut this, cx);
        this
    }

    fn want(&self) -> Want {
        wants::pulse(&self.repo, &self.day)
    }

    fn header(&self, cx: &App) -> Div {
        let p = cx.palette();
        let format_day = |iso: &str| time::day(&format!("{iso}T00:00:00Z")).unwrap_or_else(|| iso.to_string());
        let range = format!("{} – {}", format_day(self.day.get(..10).unwrap_or(&self.day)), format_day(&self.today));
        let (account, repo, current) = (self.account, self.repo.clone(), self.period);
        let picker = Button::new("pulse-period")
            .small()
            .label(format!("Period: {}", self.words))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                PERIODS.iter().fold(menu, |menu, &(name, _, words)| {
                    let repo = repo.clone();
                    menu.item(PopupMenuItem::new(words).checked(name == current).on_click(move |_, _, cx| {
                        let route =
                            Route::Insights { repo: repo.clone(), page: InsightsTab::Pulse, period: name.into() };
                        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
                    }))
                })
            });
        hstack(12.)
            .flex_wrap()
            .justify_between()
            .child(div().text_size(px(14.)).text_color(color(p.fg_muted)).child(range))
            .child(picker)
    }

    fn overview(&self, answer: &PulseAnswer, cx: &App) -> Div {
        let p = cx.palette();
        let (merged, proposed) = (answer.merged.issue_count, answer.proposed.issue_count);
        let (closed, opened) = (answer.closed.issue_count, answer.opened.issue_count);
        let stat = |id: &'static str, icon: Octicon, tint: u32, count: u64, label: &'static str, route: Route| {
            let text = format!("{} {label}", grouped(count));
            let cell = vstack(4.)
                .id(id)
                .aria_label(text)
                .flex_1()
                .min_w(px(150.))
                .p(px(12.))
                .rounded(px(6.))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(hstack(6.).child(octicon(icon, tint).flex_none()).child(strong(grouped(count))))
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(label));
            leads_to(cell, self.account, route)
        };
        let pr_bar = vstack(6.)
            .flex_1()
            .min_w(px(220.))
            .child(bar(merged, proposed, p.bg_done_emphasis, p.bg_open_emphasis, p))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(format!("{} active pull requests", grouped(merged + proposed))),
            );
        let issue_bar = vstack(6.)
            .flex_1()
            .min_w(px(220.))
            .child(bar(closed, opened, p.bg_done_emphasis, p.bg_open_emphasis, p))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(format!("{} active issues", grouped(closed + opened))),
            );
        let merged_route = Route::list(&format!("repo:{} is:pr merged:>={}", self.repo, self.day), true);
        let proposed_route = Route::list(&format!("repo:{} is:pr is:open created:>={}", self.repo, self.day), true);
        let closed_route = Route::list(&format!("repo:{} is:issue closed:>={}", self.repo, self.day), false);
        let opened_route = Route::list(&format!("repo:{} is:issue is:open created:>={}", self.repo, self.day), false);
        let stats = div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .pt(px(8.))
            .child(stat("pulse-merged", Octicon::GitMerge, p.fg_done, merged, "Merged pull requests", merged_route))
            .child(stat(
                "pulse-proposed",
                Octicon::GitPullRequest,
                p.fg_open,
                proposed,
                "Open pull requests",
                proposed_route,
            ))
            .child(stat("pulse-closed", Octicon::IssueClosed, p.fg_done, closed, "Closed issues", closed_route))
            .child(stat("pulse-opened", Octicon::IssueOpened, p.fg_open, opened, "New issues", opened_route));
        boxed(cx)
            .p(px(16.))
            .gap(px(12.))
            .child(strong("Overview"))
            .child(div().flex().flex_wrap().gap(px(16.)).child(pr_bar).child(issue_bar))
            .child(stats)
    }

    fn commits_section(&self, answer: &PulseAnswer, cx: &App) -> Option<Div> {
        let branch_ref = answer.repository.as_ref()?.default_branch_ref.as_ref()?;
        let history = &branch_ref.target.as_ref()?.history;
        let branch = if branch_ref.name.is_empty() { "main" } else { branch_ref.name.as_str() };
        let commits: Vec<PulseCommit> = history.nodes.iter().flatten().cloned().collect();
        if history.total_count == 0 && commits.is_empty() {
            return None;
        }
        let (sentence, spans) = commit_sentence(branch, history.total_count, &commits);
        let bold = HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
        let styled = StyledText::new(sentence).with_highlights(spans.into_iter().map(|r| (r, bold)));
        let summary = div().text_size(px(14.)).child(styled);
        Some(
            card("Commits", "Commits to the default branch in this period.", cx)
                .child(summary)
                .when(!commits.is_empty(), |d| d.child(self.commits_chart.clone())),
        )
    }

    fn releases_section(&self, answer: &PulseAnswer, now: i64, cx: &App) -> Option<Div> {
        let releases = period_releases(&answer.repository.as_ref()?.releases.nodes, &self.day);
        if releases.is_empty() {
            return None;
        }
        let p = cx.palette();
        let title = if releases.len() == 1 {
            "1 Release".to_string()
        } else {
            format!("{} Releases", grouped(releases.len() as u64))
        };
        let rows = releases.into_iter().enumerate().map(|(i, rel)| {
            let name = rel.name.as_deref().filter(|s| !s.is_empty()).unwrap_or(&rel.tag_name).to_string();
            let when = rel.published_at.as_deref().map(|at| time::ago(at, now)).unwrap_or_default();
            let link = leads_to(
                strong(name.clone())
                    .id(("pulse-release", i))
                    .aria_label(name)
                    .flex_initial()
                    .min_w_0()
                    .truncate()
                    .hover(|s| s.text_color(color(p.fg_link)).underline()),
                self.account,
                Route::Release { repo: self.repo.clone(), tag: rel.tag_name.clone() },
            );
            hstack(8.)
                .px(px(16.))
                .py(px(10.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(octicon(Octicon::Tag, p.fg_muted).flex_none())
                .child(link)
                .when(!when.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(format!("published {when}")),
                    )
                })
        });
        Some(
            boxed(cx)
                .child(
                    div()
                        .px(px(16.))
                        .py(px(10.))
                        .bg(color(p.bg_muted))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(strong(title)),
                )
                .children(rows),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn group_section(
        &self,
        id: &'static str,
        group: &SearchGroup,
        singular: &str,
        plural: &str,
        verb: &str,
        icon: Octicon,
        tint: u32,
        is_pr: bool,
        time_verb: &str,
        list_route: Route,
        now: i64,
        cx: &App,
    ) -> Option<Div> {
        let items: Vec<&PulseItem> = group.nodes.iter().flatten().collect();
        if items.is_empty() && group.issue_count == 0 {
            return None;
        }
        let p = cx.palette();
        let total = group.issue_count.max(items.len() as u64);
        let heading =
            group_heading(total, singular, plural, verb, (total == items.len() as u64).then(|| people_count(&items)));
        let shown = items.len().min(MAX_SHOWN);
        let rows = items.iter().take(MAX_SHOWN).enumerate().map(|(i, item)| {
            let route = if is_pr {
                Route::pull(&self.repo, item.number)
            } else {
                Route::Issue { repo: self.repo.clone(), number: item.number }
            };
            let title = cards::pointed(
                leads_to(
                    strong(item.title.clone())
                        .id((id, i))
                        .aria_label(format!("#{} {}", item.number, item.title))
                        .flex_initial()
                        .min_w_0()
                        .truncate()
                        .hover(|s| s.text_color(color(p.fg_link)).underline()),
                    self.account,
                    route,
                ),
                self.account,
                Subject::Thread { repo: self.repo.clone(), number: item.number },
            );
            let ts = match time_verb {
                "merged" => item.merged_at.as_deref().or(item.closed_at.as_deref()).or(item.created_at.as_deref()),
                "closed" => item.closed_at.as_deref().or(item.created_at.as_deref()),
                _ => item.created_at.as_deref(),
            };
            let when = ts.map(|at| time::ago(at, now)).filter(|s| !s.is_empty());
            let meta = match when {
                Some(ago) => format!("#{} {time_verb} {ago}", item.number),
                None => format!("#{}", item.number),
            };
            hstack(10.)
                .px(px(16.))
                .py(px(10.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(octicon(icon, tint).flex_none())
                .child(
                    vstack(2.)
                        .flex_1()
                        .min_w_0()
                        .child(title)
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(meta)),
                )
        });
        let more = (total as usize).saturating_sub(shown);
        let more_row = (more > 0).then(|| {
            let text = format!("and {} more", grouped(more as u64));
            let link = leads_to(
                div()
                    .id((id, MAX_SHOWN + 1))
                    .aria_label(text.clone())
                    .text_size(px(12.))
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .child(text),
                self.account,
                list_route,
            );
            div().px(px(16.)).py(px(10.)).border_t_1().border_color(color(p.border_muted)).child(link)
        });
        Some(
            boxed(cx)
                .child(
                    div()
                        .px(px(16.))
                        .py(px(10.))
                        .bg(color(p.bg_muted))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(strong(heading)),
                )
                .children(rows)
                .children(more_row),
        )
    }
}

impl Part for Pulse {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![self.want()]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let saved = hub(cx).read(cx).saved::<PulseAnswer>(self.account, &self.want());
        self.answer = saved.map(|a| (*a).clone());
        let commits: Vec<PulseCommit> = self
            .answer
            .as_ref()
            .and_then(|a| a.repository.as_ref())
            .and_then(|r| r.default_branch_ref.as_ref())
            .and_then(|b| b.target.as_ref())
            .map(|t| t.history.nodes.iter().flatten().cloned().collect())
            .unwrap_or_default();
        let data = author_chart_data(&commits);
        self.commits_chart.update(cx, |chart, cx| chart.set(data, cx));
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Pulse {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.header(cx);
        let Some(answer) = &self.answer else {
            return scrolled(
                "pulse",
                vstack(16.).child(header).child(missing(self, &self.want(), "No activity yet.", cx)),
            );
        };
        let p = cx.palette();
        let now = time::now();
        let merged_route = Route::list(&format!("repo:{} is:pr merged:>={}", self.repo, self.day), true);
        let proposed_route = Route::list(&format!("repo:{} is:pr is:open created:>={}", self.repo, self.day), true);
        let closed_route = Route::list(&format!("repo:{} is:issue closed:>={}", self.repo, self.day), false);
        let opened_route = Route::list(&format!("repo:{} is:issue is:open created:>={}", self.repo, self.day), false);
        let groups = [
            self.group_section(
                "pulse-merged-row",
                &answer.merged,
                "Pull request",
                "Pull requests",
                "merged",
                Octicon::GitMerge,
                p.fg_done,
                true,
                "merged",
                merged_route,
                now,
                cx,
            ),
            self.group_section(
                "pulse-proposed-row",
                &answer.proposed,
                "Pull request",
                "Pull requests",
                "proposed",
                Octicon::GitPullRequest,
                p.fg_open,
                true,
                "opened",
                proposed_route,
                now,
                cx,
            ),
            self.group_section(
                "pulse-closed-row",
                &answer.closed,
                "Issue",
                "Issues",
                "closed",
                Octicon::IssueClosed,
                p.fg_done,
                false,
                "closed",
                closed_route,
                now,
                cx,
            ),
            self.group_section(
                "pulse-opened-row",
                &answer.opened,
                "New issue",
                "New issues",
                "opened",
                Octicon::IssueOpened,
                p.fg_open,
                false,
                "opened",
                opened_route,
                now,
                cx,
            ),
        ];
        let body = vstack(16.)
            .child(header)
            .child(self.overview(answer, cx))
            .children(self.commits_section(answer, cx))
            .children(self.releases_section(answer, now, cx))
            .children(groups.into_iter().flatten());
        scrolled("pulse", body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn commit(login: &str, additions: u64, deletions: u64) -> PulseCommit {
        PulseCommit {
            additions,
            deletions,
            author: Some(CommitAuthor { name: None, user: Some(PulseActor { login: login.into() }) }),
            ..Default::default()
        }
    }

    #[test]
    fn counts_commits_and_omits_lines_when_truncated() {
        let commits = vec![commit("ada", 100, 20), commit("mona", 50, 10), commit("ada", 25, 5)];
        assert_eq!(commits_by_author(&commits), vec![("ada".into(), 2), ("mona".into(), 1)]);

        let (full, spans) = commit_sentence("main", 3, &commits);
        assert_eq!(
            full,
            "Excluding merges, 2 authors have pushed 3 commits to main. There have been 175 additions and 35 deletions."
        );
        let bold: Vec<&str> = spans.into_iter().map(|r| &full[r]).collect();
        assert_eq!(bold, ["2 authors", "3 commits", "175 additions", "35 deletions"]);

        let (partial, _) = commit_sentence("main", 37, &commits);
        assert_eq!(partial, "37 commits have been pushed to main. The latest 3 are from 2 authors.");
    }

    #[test]
    fn merges_arent_counted_as_work() {
        let merge = PulseCommit { parents: Count { total_count: 2 }, ..commit("mona", 900, 900) };
        let (text, _) = commit_sentence("main", 2, &[commit("ada", 1, 0), merge.clone()]);
        assert_eq!(
            text,
            "Excluding merges, 1 author has pushed 1 commit to main. There have been 1 addition and 0 deletions."
        );
        let (only, _) = commit_sentence("main", 1, &[merge]);
        assert_eq!(only, "Excluding merges, 0 authors have pushed 0 commits to main.");
    }

    #[test]
    fn a_day_is_24_hours_long() {
        let now = time::parse("2026-12-24T01:20:00Z").unwrap();
        assert_eq!(since(1, now), "2026-12-23T01:00:00Z");
        assert_eq!(since(7, now), "2026-12-17");
    }

    #[test]
    fn people_are_only_counted_when_all_are_known() {
        assert_eq!(group_heading(3, "Issue", "Issues", "closed", Some(2)), "3 Issues closed from 2 people");
        assert_eq!(group_heading(80, "New issue", "New issues", "opened", None), "80 New issues opened");
    }

    #[test]
    fn filters_releases_by_period_day() {
        let rel = |tag: &str, published: Option<&str>| PulseRelease {
            name: None,
            tag_name: tag.into(),
            published_at: published.map(Into::into),
            author: None,
        };
        let all = vec![
            Some(rel("v2.0", Some("2026-12-20T10:00:00Z"))),
            Some(rel("v1.9", Some("2026-12-10T10:00:00Z"))),
            Some(rel("draft", None)),
            None,
        ];
        let tags: Vec<&str> = period_releases(&all, "2026-12-17").into_iter().map(|r| r.tag_name.as_str()).collect();
        assert_eq!(tags, ["v2.0"]);
    }
}
