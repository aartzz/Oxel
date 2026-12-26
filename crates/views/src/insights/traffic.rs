//! Visitors, git clones, referring sites and popular content of a repository.

use std::collections::BTreeMap;

use github::insights::{PopularPath, Referrer, Traffic};
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    insights::{self as wants, Day, TrafficHistory},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Octicon, Switch,
    chart::{Chart, Data, Kind, Series, Tint},
    color, octicon, time,
};

use super::{Part, Tries, boxed, card, day_label, missing, scrolled, start};
use crate::{
    bits::{grouped, hstack, strong, vstack},
    hub, open_link,
};

/// Merges saved history days with a fresh GitHub answer, keeping the larger count per day.
fn merge_days(history: &BTreeMap<String, Day>, fresh: Option<&Traffic>) -> Vec<(String, Day)> {
    let mut days = history.clone();
    if let Some(fresh) = fresh {
        for entry in &fresh.days {
            let Some(day) = entry.timestamp.get(..10) else { continue };
            let known = days.entry(day.to_string()).or_default();
            *known = (known.0.max(entry.count), known.1.max(entry.uniques));
        }
    }
    // GitHub leaves out days on which nobody came. The chart has all days at equal distances.
    let ends = days.keys().next().and_then(|d| midnight(d)).zip(days.keys().next_back().and_then(|d| midnight(d)));
    if let Some((from, to)) = ends {
        for n in 0..=(to - from) / 86_400 {
            days.entry(time::iso_day(from + n * 86_400)).or_default();
        }
    }
    days.into_iter().collect()
}

fn midnight(iso: &str) -> Option<i64> {
    time::parse(&format!("{iso}T00:00:00Z"))
}

fn traffic_chart(name: &'static str, total_label: &'static str, days: &[(String, Day)]) -> Data {
    // One for each day, so the length is the time between the ends.
    let years = days.len() > 366;
    let label = |iso: &String| midnight(iso).map_or_else(|| iso.clone().into(), |ts| day_label(ts, years));
    Data {
        kind: Kind::Lines,
        name: name.into(),
        axis: "Day".into(),
        labels: days.iter().map(|(d, _)| label(d)).collect(),
        series: vec![
            Series::new(total_label, Tint::Accent, days.iter().map(|(_, (c, _))| *c as f64).collect()),
            Series::new("unique", Tint::Green, days.iter().map(|(_, (_, u))| *u as f64).collect()),
        ],
    }
}

pub struct TrafficPart {
    account: u64,
    repo: String,
    views: Option<Traffic>,
    clones: Option<Traffic>,
    paths: Vec<PopularPath>,
    referrers: Vec<Referrer>,
    history: TrafficHistory,
    confirm_delete: bool,
    clones_chart: Entity<Chart>,
    views_chart: Entity<Chart>,
    tries: Tries,
}

impl TrafficPart {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let clones_chart = cx.new(|cx| Chart::new(Data::default(), cx));
        let views_chart = cx.new(|cx| Chart::new(Data::default(), cx));
        let mut this = Self {
            account,
            repo,
            views: None,
            clones: None,
            paths: vec![],
            referrers: vec![],
            history: TrafficHistory::default(),
            confirm_delete: false,
            clones_chart,
            views_chart,
            tries: Tries::new(),
        };
        start(&mut this, cx);
        this
    }

    fn update_charts(&mut self, cx: &mut Context<Self>) {
        let clone_days = merge_days(&self.history.clones, self.clones.as_ref());
        let view_days = merge_days(&self.history.views, self.views.as_ref());
        let clones_data = traffic_chart("Git clones", "clones", &clone_days);
        let views_data = traffic_chart("Visitors", "views", &view_days);
        self.clones_chart.update(cx, |chart, cx| chart.set(clones_data, cx));
        self.views_chart.update(cx, |chart, cx| chart.set(views_data, cx));
    }

    fn referrers_table(&self, cx: &App) -> Div {
        let p = cx.palette();
        let head = hstack(12.)
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_muted))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.fg_muted))
            .child(div().flex_1().min_w_0().child("Site"))
            .child(div().flex_none().w(px(72.)).text_right().child("Views"))
            .child(div().flex_none().w(px(96.)).text_right().child("Unique visitors"));
        let rows: Vec<Div> = if self.referrers.is_empty() {
            vec![
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child("No referring sites in the last 14 days."),
            ]
        } else {
            self.referrers
                .iter()
                .map(|r| {
                    hstack(12.)
                        .px(px(16.))
                        .py(px(8.))
                        .border_t_1()
                        .border_color(color(p.border_muted))
                        .child(div().flex_1().min_w_0().truncate().child(r.referrer.clone()))
                        .child(div().flex_none().w(px(72.)).text_right().child(grouped(r.count)))
                        .child(div().flex_none().w(px(96.)).text_right().child(grouped(r.uniques)))
                })
                .collect()
        };
        boxed(cx)
            .child(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(strong("Referring sites")),
            )
            .child(head)
            .children(rows)
    }

    fn paths_table(&self, cx: &App) -> Div {
        let p = cx.palette();
        let account = self.account;
        let head = hstack(12.)
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_muted))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.fg_muted))
            .child(div().flex_1().min_w_0().child("Content"))
            .child(div().flex_none().w(px(72.)).text_right().child("Views"))
            .child(div().flex_none().w(px(96.)).text_right().child("Unique visitors"));
        let rows: Vec<Div> = if self.paths.is_empty() {
            vec![
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child("No popular content in the last 14 days."),
            ]
        } else {
            self.paths
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let url = format!("https://github.com{}", item.path);
                    let path_link = div()
                        .id(("traffic-path", i))
                        .role(Role::Link)
                        .aria_label(item.path.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(color(p.fg_link))
                        .cursor_pointer()
                        .hover(|s| s.underline())
                        .on_click(move |e, _, cx| {
                            cx.stop_propagation();
                            open_link(account, &url, e.modifiers().secondary(cx), cx);
                        })
                        .child(item.path.clone());
                    hstack(12.)
                        .px(px(16.))
                        .py(px(8.))
                        .border_t_1()
                        .border_color(color(p.border_muted))
                        .child(path_link)
                        .child(div().flex_none().w(px(72.)).text_right().child(grouped(item.count)))
                        .child(div().flex_none().w(px(96.)).text_right().child(grouped(item.uniques)))
                })
                .collect()
        };
        boxed(cx)
            .child(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(strong("Popular content")),
            )
            .child(head)
            .children(rows)
    }

    fn history_box(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let has_kept = !self.history.views.is_empty() || !self.history.clones.is_empty();
        let switch = Switch::new(ui::mac!("Keep a longer history on this Mac")).checked(self.history.on).on_click(
            cx.listener(|this, next: &bool, _, cx| {
                hub(cx).read(cx).engine.keep_traffic(this.account, &this.repo, *next);
                if *next {
                    this.confirm_delete = false;
                }
                this.reload(cx);
                cx.notify();
            }),
        );
        let delete = (has_kept && !self.history.on).then(|| {
            let label = if self.confirm_delete { "Really delete?" } else { "Delete the kept history" };
            let btn = Button::new("delete-traffic-history").small().label(label);
            let btn = if self.confirm_delete { btn.danger() } else { btn };
            btn.on_click(cx.listener(|this, _, _, cx| {
                if this.confirm_delete {
                    hub(cx).read(cx).engine.forget_traffic(this.account, &this.repo);
                    this.confirm_delete = false;
                    this.reload(cx);
                } else {
                    this.confirm_delete = true;
                }
                cx.notify();
            }))
        });
        boxed(cx)
            .p(px(16.))
            .gap(px(12.))
            .child(
                hstack(16.)
                    .justify_between()
                    .child(
                        vstack(4.)
                            .flex_1()
                            .min_w_0()
                            .child(strong(ui::mac!("Keep a longer history on this Mac")))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(ui::mac!("GitHub only keeps 14 days. Oxel can ask once a day while it runs, and keep the numbers in its cache on this Mac. Days it missed show as none.")),
                            ),
                    )
                    .child(switch),
            )
            .children(delete.map(|b| div().flex().child(b)))
    }
}

impl Part for TrafficPart {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![
            wants::views(&self.repo),
            wants::clones(&self.repo),
            wants::popular_paths(&self.repo),
            wants::popular_referrers(&self.repo),
        ]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        self.views = hub.saved::<Traffic>(self.account, &wants::views(&self.repo)).map(|t| (*t).clone());
        self.clones = hub.saved::<Traffic>(self.account, &wants::clones(&self.repo)).map(|t| (*t).clone());
        self.paths = hub
            .saved::<Vec<PopularPath>>(self.account, &wants::popular_paths(&self.repo))
            .map_or(vec![], |v| v.to_vec());
        self.referrers = hub
            .saved::<Vec<Referrer>>(self.account, &wants::popular_referrers(&self.repo))
            .map_or(vec![], |v| v.to_vec());
        self.history = hub.engine.traffic_history(self.account, &self.repo);
        self.update_charts(cx);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for TrafficPart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let views_want = wants::views(&self.repo);
        let err = hub(cx).read(cx).engine.page_state(self.account, &views_want.key()).error;
        if err.as_deref().is_some_and(|e| e.to_ascii_lowercase().contains("push access")) {
            let p = cx.palette();
            return scrolled(
                "traffic",
                boxed(cx).p(px(24.)).child(
                    hstack(10.).child(octicon(Octicon::Lock, p.fg_muted).flex_none()).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(14.))
                            .text_color(color(p.fg_muted))
                            .child("Only people who can push to this repository see its traffic."),
                    ),
                ),
            );
        }
        if self.views.is_none()
            && self.clones.is_none()
            && self.history.views.is_empty()
            && self.history.clones.is_empty()
        {
            return scrolled("traffic", missing(self, &views_want, "No traffic data yet.", cx));
        }
        let clones_about = match &self.clones {
            Some(c) => {
                format!("{} clones · {} unique cloners in the last 14 days", grouped(c.count), grouped(c.uniques))
            }
            None => "Clones in the last 14 days".into(),
        };
        let views_about = match &self.views {
            Some(v) => {
                format!("{} views · {} unique visitors in the last 14 days", grouped(v.count), grouped(v.uniques))
            }
            None => "Views in the last 14 days".into(),
        };
        let clones_card = card("Git clones", clones_about, cx).child(self.clones_chart.clone());
        let views_card = card("Visitors", views_about, cx).child(self.views_chart.clone());
        let wide = window.viewport_size().width >= px(1100.);
        let tables = if wide {
            div()
                .flex()
                .gap(px(16.))
                .child(self.referrers_table(cx).flex_1().min_w_0())
                .child(self.paths_table(cx).flex_1().min_w_0())
        } else {
            vstack(16.).child(self.referrers_table(cx)).child(self.paths_table(cx))
        };
        scrolled("traffic", vstack(16.).child(clones_card).child(views_card).child(tables).child(self.history_box(cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::insights::TrafficDay;

    use super::*;

    #[test]
    fn days_without_visitors_are_there_too() {
        let history = BTreeMap::from([("2026-12-30".into(), (3, 1)), ("2027-01-02".into(), (5, 2))]);
        let days = merge_days(&history, None);
        let data = traffic_chart("Visitors", "views", &days);
        assert_eq!(data.labels, ["Dec 30", "Dec 31", "Jan 1", "Jan 2"]);
        assert_eq!(data.series[0].values, [3., 0., 0., 5.]);
        assert!(merge_days(&BTreeMap::new(), None).is_empty());
    }

    #[test]
    fn merges_history_with_fresh_keeping_larger() {
        let mut history = BTreeMap::new();
        history.insert("2026-12-01".into(), (10, 4));
        history.insert("2026-12-02".into(), (20, 9));
        let fresh = Traffic {
            count: 50,
            uniques: 20,
            days: vec![
                TrafficDay { timestamp: "2026-12-02T00:00:00Z".into(), count: 15, uniques: 12 },
                TrafficDay { timestamp: "2026-12-03T00:00:00Z".into(), count: 35, uniques: 11 },
            ],
        };
        let merged = merge_days(&history, Some(&fresh));
        assert_eq!(
            merged,
            vec![("2026-12-01".into(), (10, 4)), ("2026-12-02".into(), (20, 12)), ("2026-12-03".into(), (35, 11))]
        );
    }
}
