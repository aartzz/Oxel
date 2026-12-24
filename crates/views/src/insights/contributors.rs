//! Who worked on a repository: everyone's commits over time, and each person's own.

use std::ops::Range;

use github::insights::ContributorStats;
use gpui_kit::{prelude::*, *};
use sync::{Want, insights as wants};
use ui::{
    ActiveLook, Button,
    chart::{Chart, ChartEvent, Data, Kind, Series, Tint},
    color, time,
};

use super::{Part, Tries, boxed, card, missing, scrolled, start, takes_longer};
use crate::{
    Route,
    bits::{face, hstack, leads_to, line_counts, login, vstack},
    code::with_commas,
    hub,
};

/// How many people have a chart. GitHub names a hundred, and nobody reads that many.
const SHOWN: usize = 30;

pub struct Contributors {
    account: u64,
    repo: String,
    people: Option<Vec<ContributorStats>>,
    tries: Tries,
    /// The weeks to look at, as the user dragged over them.
    range: Option<Range<usize>>,
    all: Entity<Chart>,
    /// One for each person that is shown, in their order.
    each: Vec<(ContributorStats, Entity<Chart>)>,
}

/// A person's commits and lines within some weeks.
fn within(person: &ContributorStats, range: &Range<usize>) -> (u64, u64, u64) {
    let weeks = person.weeks.get(range.clone()).unwrap_or_default();
    weeks.iter().fold((0, 0, 0), |(c, a, d), w| (c + w.commits, a + w.added, d + w.removed))
}

/// Who has commits in these weeks, the busiest first.
fn ranked(people: &[ContributorStats], range: &Range<usize>) -> Vec<ContributorStats> {
    let mut list: Vec<_> = people.iter().filter(|p| within(p, range).0 > 0).cloned().collect();
    list.sort_by_key(|p| std::cmp::Reverse(within(p, range).0));
    list.truncate(SHOWN);
    list
}

fn weeks(people: &[ContributorStats]) -> Vec<i64> {
    people.iter().map(|p| &p.weeks).max_by_key(|w| w.len()).into_iter().flatten().map(|w| w.start).collect()
}

fn chart(name: String, starts: &[i64], range: &Range<usize>, commits: impl Fn(usize) -> u64) -> Data {
    Data {
        kind: Kind::Bars,
        name: name.into(),
        axis: "Week of".into(),
        labels: starts[range.clone()].iter().map(|at| time::short_day(*at).into()).collect(),
        series: vec![Series::new("commits", Tint::Accent, range.clone().map(|i| commits(i) as f64).collect())],
    }
}

impl Contributors {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let all = cx.new(|cx| Chart::new(Data::default(), cx).ranges());
        cx.subscribe(&all, |this, _, event: &ChartEvent, cx| {
            if let ChartEvent::Range(range) = event {
                // The points are those of the range before.
                let from = this.range.as_ref().map_or(0, |r| r.start);
                this.range = range.as_ref().map(|r| r.start + from..r.end + from);
                this.draw(cx);
            }
        })
        .detach();
        let mut this = Self { account, repo, people: None, tries: Tries::new(), range: None, all, each: vec![] };
        start(&mut this, cx);
        this
    }

    fn draw(&mut self, cx: &mut Context<Self>) {
        let Some(people) = &self.people else { return };
        let starts = weeks(people);
        let range = self.range.clone().filter(|r| r.end <= starts.len()).unwrap_or(0..starts.len());
        let commits = |p: &ContributorStats, i: usize| p.weeks.get(i).map_or(0, |w| w.commits);
        let data = chart("Commits by week".into(), &starts, &range, |i| people.iter().map(|p| commits(p, i)).sum());
        self.all.update(cx, |chart, cx| chart.set(data, cx));
        self.each = ranked(people, &range)
            .into_iter()
            .map(|person| {
                let who = person.author.as_ref().map(|u| u.login.clone()).unwrap_or_default();
                let data = chart(format!("Commits of {who}"), &starts, &range, |i| commits(&person, i));
                (person, cx.new(|cx| Chart::new(data, cx).height(110.)))
            })
            .collect();
        cx.notify();
    }

    fn person(
        &self,
        rank: usize,
        person: &ContributorStats,
        chart: &Entity<Chart>,
        range: &Range<usize>,
        cx: &App,
    ) -> Div {
        let p = cx.palette();
        let (commits, added, removed) = within(person, range);
        let user = person.author.clone().unwrap_or_default();
        let count = format!("{} {}", with_commas(commits), if commits == 1 { "commit" } else { "commits" });
        let count = div()
            .id(("commits-of", rank))
            .aria_label(count.clone())
            .text_color(color(p.fg_muted))
            .hover(|s| s.text_color(color(p.fg_link)).underline())
            .child(count);
        let route = Route::CommitsBy { repo: self.repo.clone(), author: user.login.clone() };
        let about = hstack(8.)
            .text_size(px(12.))
            .child(leads_to(count, self.account, route))
            .child(line_counts(added, removed, p));
        let head = hstack(12.)
            .child(face(self.account, &user, 40., cx))
            .child(vstack(2.).flex_1().min_w_0().child(login(self.account, &user.login)).child(about))
            .child(div().text_color(color(p.fg_muted)).child(format!("#{}", rank + 1)));
        boxed(cx).p(px(16.)).gap(px(12.)).child(head).child(chart.clone())
    }
}

impl Part for Contributors {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![wants::contributors(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let saved = hub(cx).read(cx).saved::<Vec<ContributorStats>>(self.account, &wants::contributors(&self.repo));
        self.people = saved.map(|list| list.to_vec());
        self.draw(cx);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Contributors {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = wants::contributors(&self.repo);
        let slow = takes_longer(self, &want);
        let people = match &self.people {
            Some(people) if !people.is_empty() => people,
            Some(_) => return missing(self, &want, "Nobody has made a commit here yet.", cx),
            None if slow => return missing(self, &want, "GitHub is still counting. Try again in a few minutes.", cx),
            None => return missing(self, &want, "No numbers yet.", cx),
        };
        let starts = weeks(people);
        let range = self.range.clone().filter(|r| r.end <= starts.len()).unwrap_or(0..starts.len());
        let day = |at: Option<&i64>| at.and_then(|at| time::day(&format!("{}T00:00:00Z", time::iso_day(*at))));
        let from = day(starts.get(range.start)).unwrap_or_default();
        // The last week goes on until its Saturday.
        let end = starts.get(range.end.saturating_sub(1)).map(|at| at + 6 * 86_400);
        let when = format!("{from} – {}", day(end.as_ref()).unwrap_or_default());
        let reset = self.range.is_some().then(|| {
            Button::new("all-weeks").small().label("Show all weeks").on_click(cx.listener(|this, _, _, cx| {
                this.range = None;
                this.draw(cx);
            }))
        });
        let help =
            "Commits to the default branch by week, without merges. Drag over the chart to look at a part of it.";
        let two = window.viewport_size().width >= px(1100.);
        let cards = self.each.iter().enumerate().map(|(i, (person, chart))| {
            let card = self.person(i, person, chart, &range, cx);
            if two { card.flex_1().min_w_0() } else { card.w_full() }
        });
        let cards: Vec<_> = cards.collect();
        let mut rows = vec![];
        let mut cards = cards.into_iter();
        while let Some(first) = cards.next() {
            let second = if two { cards.next() } else { None };
            rows.push(div().flex().gap(px(16.)).child(first).children(second));
        }
        let all = card(when, help, cx).child(self.all.clone()).children(reset.map(|b| div().flex().child(b)));
        scrolled("contributors", vstack(16.).child(all).children(rows))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::insights::Week;

    use super::*;

    fn person(login: &str, commits: &[u64]) -> ContributorStats {
        let user = github::models::User { login: login.into(), ..Default::default() };
        let weeks = commits.iter().enumerate();
        let weeks = weeks.map(|(i, c)| Week { start: i as i64 * 604_800, added: c * 10, removed: *c, commits: *c });
        ContributorStats { author: Some(user), total: commits.iter().sum(), weeks: weeks.collect() }
    }

    #[test]
    fn the_order_follows_the_range() {
        let people = [person("ana", &[9, 0, 0, 1]), person("bo", &[0, 2, 3, 0]), person("cy", &[0, 0, 0, 0])];
        let names = |range| ranked(&people, &range).iter().map(|p| p.author.clone().unwrap().login).collect::<Vec<_>>();
        assert_eq!(names(0..4), ["ana", "bo"]);
        assert_eq!(names(1..4), ["bo", "ana"]);
        assert_eq!(names(1..3), ["bo"]);
        assert_eq!(within(&people[1], &(1..3)), (5, 50, 5));
    }
}
