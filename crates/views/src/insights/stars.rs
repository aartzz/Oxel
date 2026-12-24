//! How a repository's stars grew over time.

use gpui_kit::{prelude::*, *};
use serde::Deserialize;
use sync::{Want, insights as wants, profile};
use ui::{
    ActiveLook, Octicon,
    chart::{Chart, Data, Kind, Series, Tint},
    color, octicon, time,
};

use super::{Part, Tries, boxed, card, day_label, missing, over_a_year, scrolled, start};
use crate::{
    Route,
    bits::{grouped, hstack, leads_to, vstack},
    hub,
};

const PER_PAGE: u64 = 100;
const MAX_PAGES: u64 = 400;
const SAMPLE_LIMIT: u64 = 12;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct StarEntry {
    starred_at: String,
}

/// Picks up to 12 evenly spaced 1-based page numbers, always including the first and last.
fn choose_pages(total_stars: u64) -> Vec<u64> {
    if total_stars == 0 {
        return vec![];
    }
    let last = total_stars.div_ceil(PER_PAGE).min(MAX_PAGES);
    if last <= SAMPLE_LIMIT {
        return (1..=last).collect();
    }
    let mut pages = Vec::with_capacity(SAMPLE_LIMIT as usize);
    for i in 0..SAMPLE_LIMIT {
        let page = 1 + (i * (last - 1)) / (SAMPLE_LIMIT - 1);
        if pages.last() != Some(&page) {
            pages.push(page);
        }
    }
    pages
}

/// Turns sampled `(page, entries)` into `(unix_seconds, star_count)` points ending at `now`.
fn build_points(total_stars: u64, pages: &[(u64, Vec<StarEntry>)], now: i64) -> Vec<(i64, u64)> {
    let mut points: Vec<(i64, u64)> = Vec::new();
    for (page, entries) in pages {
        let before = PER_PAGE * page.saturating_sub(1);
        // A saved page can be older than the total, which went down since.
        let known = entries.iter().zip(before + 1..).filter_map(|(e, n)| Some((time::parse(&e.starred_at)?, n)));
        points.extend(known.map(|(ts, n)| (ts, n.min(total_stars))));
    }
    if let Some(&(last, _)) = points.last() {
        points.push((now.max(last), total_stars));
    }
    points
}

/// How many points the line has.
const POINTS: i64 = 60;

/// The same line with points at equal distances in time, as the chart draws them.
fn spread(points: &[(i64, u64)]) -> Vec<(i64, u64)> {
    let (Some(&(from, _)), Some(&(to, _))) = (points.first(), points.last()) else { return vec![] };
    let count = ((to - from) / 86_400).clamp(1, POINTS);
    let at = |ts: i64| {
        let next = points.partition_point(|(t, _)| *t <= ts).min(points.len() - 1);
        let ((t0, n0), (t1, n1)) = (points[next.saturating_sub(1)], points[next]);
        let part = if t1 > t0 { ((ts - t0) as f64 / (t1 - t0) as f64).clamp(0., 1.) } else { 1. };
        (n0 as f64 + (n1 as f64 - n0 as f64) * part).round() as u64
    };
    (0..=count).map(|i| from + (to - from) * i / count).map(|ts| (ts, at(ts))).collect()
}

fn stars_chart(points: &[(i64, u64)]) -> Data {
    let multi_year = points.first().zip(points.last()).is_some_and(|((a, _), (b, _))| over_a_year(*a, *b));
    Data {
        kind: Kind::Lines,
        name: "Stars over time".into(),
        axis: "Date".into(),
        labels: points.iter().map(|(ts, _)| day_label(*ts, multi_year)).collect(),
        series: vec![Series::new("stars", Tint::Accent, points.iter().map(|(_, n)| *n as f64).collect())],
    }
}

pub struct Stars {
    account: u64,
    repo: String,
    total: Option<u64>,
    has_points: bool,
    chart: Entity<Chart>,
    tries: Tries,
}

impl Stars {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let chart = cx.new(|cx| Chart::new(Data::default(), cx));
        let mut this = Self { account, repo, total: None, has_points: false, chart, tries: Tries::new() };
        start(&mut this, cx);
        this
    }
}

impl Part for Stars {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all = vec![profile::repo_head(&self.repo)];
        if let Some(head) = hub(cx).read(cx).repo_head(self.account, &self.repo) {
            for page in choose_pages(head.stargazer_count) {
                all.push(wants::stars(&self.repo, page));
            }
        }
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        self.total = hub.repo_head(self.account, &self.repo).map(|h| h.stargazer_count);
        let Some(total) = self.total else {
            self.has_points = false;
            return;
        };
        let mut samples = Vec::new();
        for page in choose_pages(total) {
            if let Some(entries) = hub.saved::<Vec<StarEntry>>(self.account, &wants::stars(&self.repo, page)) {
                samples.push((page, entries.to_vec()));
            }
        }
        let points = build_points(total, &samples, time::now());
        self.has_points = !points.is_empty();
        let data = stars_chart(&spread(&points));
        self.chart.update(cx, |chart, cx| chart.set(data, cx));
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Stars {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(total) = self.total else {
            return scrolled("stars", missing(self, &profile::repo_head(&self.repo), "No star data yet.", cx));
        };
        let p = cx.palette();
        if total == 0 {
            return scrolled(
                "stars",
                boxed(cx).p(px(24.)).child(
                    hstack(10.).child(octicon(Octicon::Star, p.fg_muted).flex_none()).child(
                        div()
                            .text_size(px(14.))
                            .text_color(color(p.fg_muted))
                            .child("Nobody has starred this repository yet."),
                    ),
                ),
            );
        }
        if !self.has_points {
            return scrolled("stars", missing(self, &wants::stars(&self.repo, 1), "Loading star history…", cx));
        }
        let about = if total > MAX_PAGES * PER_PAGE {
            format!("{} stars total. GitHub lists the first 40,000.", grouped(total))
        } else {
            format!("{} {}", grouped(total), if total == 1 { "star" } else { "stars" })
        };
        let stargazers_label = format!("View all {} stargazers", grouped(total));
        let stargazers_link = leads_to(
            hstack(6.)
                .id("stars-all-stargazers")
                .aria_label(stargazers_label.clone())
                .text_size(px(14.))
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child(octicon(Octicon::Star, p.fg_link).flex_none())
                .child(stargazers_label),
            self.account,
            Route::Stargazers(self.repo.clone()),
        );
        let chart_card = card("Stars", about, cx).child(self.chart.clone());
        scrolled("stars", vstack(16.).child(chart_card).child(div().flex().child(stargazers_link)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::sync::Arc;

    use serde_json::json;

    use super::*;

    fn entry(ts: &str) -> StarEntry {
        StarEntry { starred_at: ts.into() }
    }

    #[test]
    fn points_are_spread_over_time() {
        let day = 86_400;
        let even = spread(&[(0, 1), (10 * day, 101), (100 * day, 191)]);
        assert_eq!((even.len(), even[0], even[60]), (61, (0, 1), (100 * day, 191)));
        assert_eq!(even[6], (10 * day, 101));
        assert_eq!(even[33].1, 146);
        assert_eq!(spread(&[(0, 5), (0, 5)]), [(0, 5), (0, 5)]);
        assert!(spread(&[]).is_empty());
    }

    #[test]
    fn chooses_pages_evenly_with_endpoints_and_cap() {
        assert_eq!(choose_pages(0), Vec::<u64>::new());
        assert_eq!(choose_pages(1), vec![1]);
        assert_eq!(choose_pages(250), vec![1, 2, 3]);
        assert_eq!(choose_pages(1200), (1..=12).collect::<Vec<_>>());

        let many = choose_pages(10_000);
        assert_eq!(many.len(), 12);
        assert_eq!(many.first(), Some(&1));
        assert_eq!(many.last(), Some(&100));
        assert!(many.windows(2).all(|w| w[0] < w[1]));

        let huge = choose_pages(85_000);
        assert_eq!(huge.len(), 12);
        assert_eq!(huge.first(), Some(&1));
        assert_eq!(huge.last(), Some(&400));
    }

    #[test]
    fn builds_points_and_formats_labels() {
        let p1 = vec![entry("2024-01-10T00:00:00Z"), entry("2024-02-01T00:00:00Z")];
        let p400 = (0..100).map(|_| entry("2025-06-15T00:00:00Z")).collect::<Vec<_>>();
        let now = time::parse("2026-12-24T00:00:00Z").unwrap();
        let points = build_points(55_000, &[(1, p1), (400, p400)], now);
        assert_eq!(points.len(), 103);
        assert_eq!((points[0].1, points[1].1), (1, 2));
        assert_eq!((points[2].1, points[101].1), (39_901, 40_000));
        assert_eq!(points[102], (now, 55_000));

        let data = stars_chart(&points);
        assert_eq!(data.labels[0], "Jan 10, 2024");
        assert_eq!(data.labels[102], "Dec 24, 2026");

        let short_range =
            vec![(time::parse("2026-11-01T00:00:00Z").unwrap(), 1), (time::parse("2026-12-24T00:00:00Z").unwrap(), 42)];
        let short_data = stars_chart(&short_range);
        assert_eq!(short_data.labels[0], "Nov 1");
        assert_eq!(short_data.labels[1], "Dec 24");
    }

    #[test]
    fn a_small_repository_shows_when_its_stars_came() {
        let day = 86_400;
        let at = |n: i64| time::parse("2026-01-01T00:00:00Z").unwrap() + n * day;
        // Nine on the first day, one after 50 days: not a steady climb.
        let entries: Vec<StarEntry> =
            (0..10).map(|i| entry(&format!("{}T00:00:00Z", time::iso_day(at(if i < 9 { 0 } else { 50 }))))).collect();
        let line = spread(&build_points(10, &[(1, entries)], at(60)));
        let on = |n: i64| line.iter().find(|(ts, _)| *ts == at(n)).unwrap().1;
        assert_eq!((on(0), on(20), on(50), on(60)), (9, 9, 10, 10));
    }

    fn install_test_hub(dir: &std::path::Path, cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
        let ana = github::models::User { id: 1, login: "ana".into(), ..Default::default() };
        store.save_account(&ana).unwrap();
        let mut config = sync::Config::new(dir.into());
        (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
        config.gh = Some("/nowhere/gh".into());
        let vault = Arc::new(github::vault::MemoryVault::default());
        let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
            crate::Hub::install(store, engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
        });
    }

    #[gpui_kit::test]
    fn loads_stars_into_chart(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        install_test_hub(dir.path(), cx);
        let head_key = profile::repo_head("acme/rocket").key();
        let head_body = json!({
            "repository": {
                "nameWithOwner": "acme/rocket",
                "stargazerCount": 250
            }
        })
        .to_string();
        let p1_key = wants::stars("acme/rocket", 1).key();
        let p1_body = json!([
            { "starred_at": "2026-10-01T00:00:00Z", "user": { "login": "a" } },
            { "starred_at": "2026-10-15T00:00:00Z", "user": { "login": "b" } }
        ])
        .to_string();
        let p3_key = wants::stars("acme/rocket", 3).key();
        let p3_body = json!([
            { "starred_at": "2026-11-20T00:00:00Z", "user": { "login": "c" } },
            { "starred_at": "2026-12-20T00:00:00Z", "user": { "login": "d" } }
        ])
        .to_string();
        cx.update(|cx| {
            let store = &hub(cx).read(cx).store;
            store.save_page(1, &head_key, &head_body, None, None).unwrap();
            store.save_page(1, &p1_key, &p1_body, None, None).unwrap();
            store.save_page(1, &p3_key, &p3_body, None, None).unwrap();
        });
        let view = cx.add_window(|_, cx| Stars::new(1, "acme/rocket".into(), cx));
        view.update(cx, |stars, _, cx| {
            assert_eq!(stars.total, Some(250));
            assert!(stars.has_points);
            let data = stars.chart.read(cx).data();
            let values = &data.series[0].values;
            assert_eq!((values.first(), values.last()), (Some(&1.), Some(&250.)));
            assert!(values.is_sorted());
        })
        .unwrap();
    }
}
