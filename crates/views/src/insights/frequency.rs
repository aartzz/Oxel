//! Commit activity, punch card and code frequency charts.

use github::insights::{CodeFrequency, CommitWeek, PunchCard};
use gpui_kit::{prelude::*, *};
use sync::{Want, insights as wants};
use ui::{
    ActiveLook,
    chart::{Chart, ChartEvent, Data, Kind, Series, Tint},
    color, time,
};

use super::{Part, Tries, boxed, card, day_label, missing, over_a_year, scrolled, start, takes_longer};
use crate::hub;

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn weekly_data(weeks: &[CommitWeek]) -> Data {
    Data {
        kind: Kind::Bars,
        name: "Commits by week".into(),
        axis: "Week of".into(),
        labels: weeks.iter().map(|w| time::short_day(w.week).into()).collect(),
        series: vec![Series::new("commits", Tint::Accent, weeks.iter().map(|w| w.total as f64).collect())],
    }
}

fn week_days_data(week: &CommitWeek) -> Data {
    let values = (0..7).map(|i| week.days.get(i).copied().unwrap_or(0) as f64).collect();
    Data {
        kind: Kind::Bars,
        name: format!("Week of {}", time::short_day(week.week)).into(),
        axis: "Day".into(),
        labels: DAYS.into_iter().map(SharedString::from).collect(),
        series: vec![Series::new("commits", Tint::Accent, values)],
    }
}

fn punch_card_data(points: &PunchCard) -> Data {
    let mut grid = [[0.0_f64; 24]; 7];
    for &(day, hour, commits) in points {
        if let (Some(row), Some(h)) = (grid.get_mut(day as usize), usize::try_from(hour).ok().filter(|h| *h < 24)) {
            row[h] = commits as f64;
        }
    }
    let labels = (0..24).map(|h| format!("{h}:00").into()).collect();
    let series =
        DAYS.into_iter().enumerate().map(|(d, name)| Series::new(name, Tint::Green, grid[d].to_vec())).collect();
    Data { kind: Kind::Heat, name: "When people commit".into(), axis: "Hour".into(), labels, series }
}

fn frequency_data(weeks: &CodeFrequency) -> Data {
    let years = weeks.first().zip(weeks.last()).is_some_and(|((a, _, _), (b, _, _))| over_a_year(*a, *b));
    Data {
        kind: Kind::Lines,
        name: "Code frequency".into(),
        axis: "Week of".into(),
        labels: weeks.iter().map(|(w, _, _)| day_label(*w, years)).collect(),
        series: vec![
            Series::new("additions", Tint::Green, weeks.iter().map(|(_, a, _)| *a as f64).collect()),
            Series::new("deletions", Tint::Red, weeks.iter().map(|(_, _, d)| *d as f64).collect()),
        ],
    }
}

pub struct Commits {
    account: u64,
    repo: String,
    weeks: Option<Vec<CommitWeek>>,
    punch: Option<PunchCard>,
    picked: Option<usize>,
    tries: Tries,
    by_week: Entity<Chart>,
    by_day: Entity<Chart>,
    heat: Entity<Chart>,
}

impl Commits {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let by_week = cx.new(|cx| Chart::new(Data::default(), cx).clicks());
        cx.subscribe(&by_week, |this, _, event: &ChartEvent, cx| {
            if let ChartEvent::Picked(i) = event {
                this.picked = Some(*i);
                this.draw_week(cx);
                cx.notify();
            }
        })
        .detach();
        let by_day = cx.new(|cx| Chart::new(Data::default(), cx).height(160.));
        let heat = cx.new(|cx| Chart::new(Data::default(), cx));
        let mut this =
            Self { account, repo, weeks: None, punch: None, picked: None, tries: Tries::new(), by_week, by_day, heat };
        start(&mut this, cx);
        this
    }

    fn selected_week(&self) -> Option<&CommitWeek> {
        let weeks = self.weeks.as_ref()?;
        let i = self.picked.filter(|i| *i < weeks.len()).unwrap_or_else(|| weeks.len().saturating_sub(1));
        weeks.get(i)
    }

    fn draw_week(&mut self, cx: &mut Context<Self>) {
        if let Some(week) = self.selected_week().cloned() {
            self.by_day.update(cx, |chart, cx| chart.set(week_days_data(&week), cx));
        }
    }
}

impl Part for Commits {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![wants::commit_activity(&self.repo), wants::punch_card(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let weeks = hub.saved::<Vec<CommitWeek>>(self.account, &wants::commit_activity(&self.repo));
        let punch = hub.saved::<PunchCard>(self.account, &wants::punch_card(&self.repo));
        self.weeks = weeks.map(|w| w.to_vec());
        self.punch = punch.map(|p| p.to_vec());
        if let Some(weeks) = &self.weeks {
            let data = weekly_data(weeks);
            self.by_week.update(cx, |chart, cx| chart.set(data, cx));
            self.draw_week(cx);
        }
        if let Some(punch) = &self.punch {
            let data = punch_card_data(punch);
            self.heat.update(cx, |chart, cx| chart.set(data, cx));
        }
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Commits {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = wants::commit_activity(&self.repo);
        let slow = takes_longer(self, &want);
        match &self.weeks {
            Some(weeks) if weeks.iter().any(|w| w.total > 0) => {}
            Some(_) => return missing(self, &want, "No commits in the last year.", cx),
            None if slow => return missing(self, &want, "GitHub is still counting. Try again in a few minutes.", cx),
            None => return missing(self, &want, "No numbers yet.", cx),
        }
        let week_label = self
            .selected_week()
            .map(|w| format!("Week of {}", time::short_day(w.week)))
            .unwrap_or_else(|| "Selected week".into());
        let p = cx.palette();
        let weekly = card("Commits by week", "Click a week to see its commits by day.", cx)
            .child(self.by_week.clone())
            .child(
                div()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(week_label),
            )
            .child(self.by_day.clone());

        let punch_want = wants::punch_card(&self.repo);
        let punch_slow = takes_longer(self, &punch_want);
        let punch_section: AnyElement = match &self.punch {
            Some(points) if points.iter().any(|(_, _, c)| *c > 0) => {
                card("When people commit", "Commits by day of the week and hour.", cx)
                    .child(self.heat.clone())
                    .into_any_element()
            }
            Some(_) => missing(self, &punch_want, "No commits yet.", cx),
            None if punch_slow => {
                missing(self, &punch_want, "GitHub is still counting. Try again in a few minutes.", cx)
            }
            None => missing(self, &punch_want, "No numbers yet.", cx),
        };
        scrolled("commits", div().flex().flex_col().gap(px(16.)).child(weekly).child(punch_section))
    }
}

pub struct Frequency {
    account: u64,
    repo: String,
    weeks: Option<CodeFrequency>,
    tries: Tries,
    chart: Entity<Chart>,
}

impl Frequency {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let chart = cx.new(|cx| Chart::new(Data::default(), cx));
        let mut this = Self { account, repo, weeks: None, tries: Tries::new(), chart };
        start(&mut this, cx);
        this
    }
}

impl Part for Frequency {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![wants::code_frequency(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let saved = hub(cx).read(cx).saved::<CodeFrequency>(self.account, &wants::code_frequency(&self.repo));
        self.weeks = saved.map(|w| w.to_vec());
        if let Some(weeks) = &self.weeks {
            let data = frequency_data(weeks);
            self.chart.update(cx, |chart, cx| chart.set(data, cx));
        }
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Frequency {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = wants::code_frequency(&self.repo);
        let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
        if state.error.as_deref().is_some_and(|e| e.contains("10000 commits")) {
            let p = cx.palette();
            return boxed(cx)
                .min_h(px(240.))
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .text_color(color(p.fg_muted))
                .child("GitHub only counts this for repositories with fewer than 10,000 commits.")
                .into_any_element();
        }
        let slow = takes_longer(self, &want);
        match &self.weeks {
            Some(weeks) if !weeks.is_empty() => {}
            Some(_) => return missing(self, &want, "No commits yet.", cx),
            None if slow => return missing(self, &want, "GitHub is still counting. Try again in a few minutes.", cx),
            None => return missing(self, &want, "No numbers yet.", cx),
        }
        let body = card("Code frequency", "Lines added and removed each week.", cx).child(self.chart.clone());
        scrolled("code-frequency", body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn builds_punch_card_grid() {
        let data = punch_card_data(&vec![(0, 0, 2), (3, 14, 9), (6, 23, 1), (9, 99, 5)]);
        assert_eq!(data.kind, Kind::Heat);
        assert_eq!(data.labels.len(), 24);
        assert_eq!(data.labels[0].as_ref(), "0:00");
        assert_eq!(data.labels[23].as_ref(), "23:00");
        assert_eq!(data.series.len(), 7);
        assert_eq!(data.series[0].name.as_ref(), "Sun");
        assert_eq!(data.series[0].values[0], 2.0);
        assert_eq!(data.series[3].values[14], 9.0);
        assert_eq!(data.series[6].values[23], 1.0);
    }

    #[test]
    fn builds_code_frequency_series() {
        let data = frequency_data(&vec![(1_700_000_000, 120, -45), (1_700_604_800, 30, -10)]);
        assert_eq!(data.kind, Kind::Lines);
        assert_eq!(data.labels[0], "Nov 14");
        let years = frequency_data(&vec![(1_700_000_000, 1, 0), (1_763_000_000, 1, 0)]);
        assert_eq!(years.labels[0], "Nov 14, 2023");
        assert_eq!(data.series[0].name.as_ref(), "additions");
        assert_eq!(data.series[0].tint, Tint::Green);
        assert_eq!(data.series[0].values, vec![120.0, 30.0]);
        assert_eq!(data.series[1].name.as_ref(), "deletions");
        assert_eq!(data.series[1].tint, Tint::Red);
        assert_eq!(data.series[1].values, vec![-45.0, -10.0]);
    }
}
