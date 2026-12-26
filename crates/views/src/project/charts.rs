//! Local charts use the same items and grouping rules as the current project view.
use super::*;
use crate::bits::{page_column, subheading};
use github::projects::{Field, WorkflowsAnswer};
use serde::{Deserialize, Serialize};
use ui::{
    chart::{Chart, Data, Kind, Series, Tint},
    menu_item,
};

pub(super) enum Report {
    Workflows { pages: Vec<std::rc::Rc<WorkflowsAnswer>>, key: String, missing: bool },
    Charts(Charts),
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Axes {
    by: String,
    split: String,
}
pub(super) struct Charts {
    axes: Axes,
    counts: Entity<Chart>,
    weeks: Entity<Chart>,
    page: usize,
    pages: usize,
}

fn eligible(f: &Field) -> bool {
    !f.id.is_empty()
        && matches!(
            f.data_type.as_str(),
            "SINGLE_SELECT" | "ITERATION" | "ASSIGNEES" | "LABELS" | "MILESTONE" | "REPOSITORY"
        )
}
fn tint(name: Option<&str>, index: usize) -> Tint {
    match name {
        Some("BLUE") => Tint::Accent,
        Some("GREEN") => Tint::Green,
        Some("YELLOW") => Tint::Orange,
        Some("ORANGE") => Tint::Severe,
        Some("RED") => Tint::Red,
        Some("PINK") => Tint::Pink,
        Some("PURPLE") => Tint::Purple,
        Some("GRAY") => Tint::Gray,
        _ => Tint::ALL[index % Tint::ALL.len()],
    }
}
fn weekly(items: &[Item], today: i64) -> Data {
    let start = today - i64::from(dates::weekday(today)) - 77;
    let mut values = vec![0.; 12];
    for item in items {
        if let Some(day) = item.content.as_ref().and_then(|c| c.closed_at.as_deref()).and_then(dates::parse_day)
            && (start..=today).contains(&day)
        {
            values[((day - start) / 7) as usize] += 1.;
        }
    }
    Data {
        kind: Kind::Bars,
        name: "Closed per week".into(),
        axis: "Week of (UTC)".into(),
        labels: (0..12).map(|i| dates::format_iso_day(start + 7 * i).into()).collect(),
        series: vec![Series::new("Closed", Tint::Purple, values)],
    }
}

// Keep the legend and the table bounded even with thousands of different labels.
const PER_PAGE: usize = 24;
fn counts(items: &[Item], by: &Field, split: Option<&Field>, page: usize) -> (Data, usize) {
    let indices: Vec<_> = (0..items.len()).collect();
    let groups = model::group(items, &indices, by, false);
    let labels = groups.iter().map(|g| g.name.clone().into()).collect();
    let mut series = vec![];
    let mut pages = 1;
    if let Some(split) = split {
        let parts = model::group(items, &indices, split, false);
        pages = parts.len().div_ceil(PER_PAGE).max(1);
        let mut columns = vec![Vec::new(); items.len()];
        for (i, g) in groups.iter().enumerate() {
            for &item in &g.items {
                columns[item].push(i);
            }
        }
        for (i, g) in parts.iter().enumerate().skip(page.min(pages - 1) * PER_PAGE).take(PER_PAGE) {
            let mut values = vec![0.; groups.len()];
            for &item in &g.items {
                for &col in &columns[item] {
                    values[col] += 1.;
                }
            }
            series.push(Series::new(g.name.clone(), tint(g.color.as_deref(), i), values));
        }
    } else if by.data_type == "SINGLE_SELECT" {
        for (i, g) in groups.iter().enumerate() {
            let mut values = vec![0.; groups.len()];
            values[i] = g.items.len() as f64;
            series.push(Series::new(g.name.clone(), tint(g.color.as_deref(), i), values));
        }
    } else {
        series.push(Series::new("Items", Tint::Accent, groups.iter().map(|g| g.items.len() as f64).collect()));
    }
    (
        Data {
            kind: Kind::Bars,
            name: format!("Items by {}", by.name).into(),
            axis: by.name.clone().into(),
            labels,
            series,
        },
        pages,
    )
}

impl ProjectPage {
    pub(super) fn show_report(&mut self, workflows: bool, cx: &mut Context<Self>) {
        let Some(p) = &self.project else { return };
        self.report = Some(if workflows {
            Report::Workflows { pages: vec![], key: String::new(), missing: false }
        } else {
            let axes =
                hub(cx).read(cx).store.setting(&format!("project_chart:{}", p.id)).ok().flatten().unwrap_or_default();
            Report::Charts(Charts {
                axes,
                counts: cx.new(|cx| Chart::new(Data::default(), cx)),
                weeks: cx.new(|cx| Chart::new(Data::default(), cx)),
                page: 0,
                pages: 1,
            })
        });
        self.refresh_report(Some(FRESH), cx);
        cx.notify();
    }
    pub(super) fn refresh_report(&mut self, age: Option<u64>, cx: &mut Context<Self>) {
        if matches!(self.report, Some(Report::Workflows { .. })) {
            let mut pages = Vec::new();
            let mut cursor = None::<String>;
            let mut seen = HashSet::new();
            loop {
                let want = wants::workflows(&self.owner, self.number, cursor.as_deref());
                let key = want.key();
                self.ask(want.clone(), age, cx);
                let Some(answer) =
                    hub(cx).read(cx).saved::<WorkflowsAnswer>(self.account, &want).filter(|a| a.workflows().is_some())
                else {
                    self.report = Some(Report::Workflows { pages, key, missing: true });
                    break;
                };
                cursor = answer.next().map(String::from);
                pages.push(answer);
                if cursor.is_none() || !seen.insert(cursor.clone()) || pages.len() >= 20 {
                    self.report = Some(Report::Workflows { pages, key, missing: cursor.is_some() });
                    break;
                }
            }
            return;
        }
        let (Some(Report::Charts(c)), Some(p)) = (&mut self.report, &self.project) else { return };
        let mut fields = p.fields.iter().filter(|f| eligible(f));
        if let Some(by) = fields.clone().find(|f| f.id == c.axes.by).or_else(|| fields.next()) {
            c.axes.by = by.id.clone();
            let split = p.fields.iter().find(|f| eligible(f) && f.id == c.axes.split && f.id != by.id);
            if split.is_none() {
                c.axes.split.clear();
            }
            let (data, pages) = counts(&self.items, by, split, c.page);
            c.pages = pages;
            c.page = c.page.min(pages - 1);
            c.counts.update(cx, |chart, cx| chart.set(data, cx));
        } else {
            c.axes = Axes::default();
        }
        let data = weekly(&self.items, ui::time::now().div_euclid(86400));
        c.weeks.update(cx, |chart, cx| chart.set(data, cx));
    }
    fn axis_menu(&self, c: &Charts, split: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let selected = if split { &c.axes.split } else { &c.axes.by };
        let mut options = vec![];
        if split {
            options.push((String::new(), "None".to_owned()));
        }
        options.extend(
            self.project
                .iter()
                .flat_map(|p| &p.fields)
                .filter(|f| eligible(f) && (!split || f.id != c.axes.by))
                .map(|f| (f.id.clone(), f.name.clone())),
        );
        let name = options.iter().find(|(id, _)| id == selected).map_or("None", |(_, name)| name.as_str());
        let label = if split { format!("Split by {name}") } else { format!("Group by {name}") };
        let view = cx.weak_entity();
        Button::new(if split { "split-by" } else { "group-by" }).label(label).dropdown_caret(true).dropdown_menu(
            move |mut menu, _, _| {
                for (id, name) in &options {
                    let view = view.clone();
                    let id = id.clone();
                    menu = menu.item(menu_item(name.clone(), Octicon::Graph).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            let (Some(Report::Charts(c)), Some(p)) = (&mut this.report, &this.project) else { return };
                            if split {
                                c.axes.split = id.clone()
                            } else {
                                c.axes.by = id.clone();
                                if c.axes.split == id {
                                    c.axes.split.clear();
                                }
                            }
                            c.page = 0;
                            let _ = hub(cx).read(cx).store.set_setting(&format!("project_chart:{}", p.id), &c.axes);
                            this.refresh_report(None, cx);
                            cx.notify();
                        });
                    }));
                }
                menu
            },
        )
    }
    pub(super) fn report_body(&self, report: &Report, w: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let title = match report {
            Report::Charts(_) => "Charts",
            Report::Workflows { .. } => "Workflows",
        };
        let mut body = vstack(16.).child(
            hstack(8.)
                .child(icon_button("back-project", Octicon::ArrowLeft, "Back to project", cx.palette()).on_click(
                    cx.listener(|this, _, w, cx| {
                        this.report = None;
                        this.focus.focus(w, cx);
                        cx.notify();
                    }),
                ))
                .child(heading(title))
                .child(
                    Button::new("refresh-report")
                        .small()
                        .label("Refresh")
                        .on_click(cx.listener(|this, _, _, cx| this.reload(Some(0), None, cx))),
                ),
        );
        match report {
            Report::Workflows { pages, key, missing } => {
                let state = hub(cx).read(cx).engine.page_state(self.account, key);
                let url =
                    Route::Project { owner: self.owner.clone(), org: self.org, number: self.number, view: None }.url();
                body = body.child(crate::outside(
                    "workflow-web",
                    "Edit workflows on github.com",
                    crate::Gap::ProjectManagement,
                    format!("{url}/workflows"),
                ));
                if let Some(e) = &state.error {
                    body = body.child(refused::failed(self.account, e, Octicon::Alert, cx));
                }
                if state.error.is_none() && !state.loading {
                    if *missing {
                        body = body.child("Couldn’t load all workflows.");
                    } else if pages.iter().all(|p| p.workflows().is_some_and(<[_]>::is_empty)) {
                        body = body.child("No workflows.");
                    }
                }
                for node in pages.iter().filter_map(|a| a.workflows()).flatten() {
                    let name = node.as_ref().and_then(|n| n.name.clone()).unwrap_or_else(|| "Unknown workflow".into());
                    let status = match node.as_ref().and_then(|n| n.enabled) {
                        Some(true) => "On",
                        Some(false) => "Off",
                        None => "Unknown",
                    };
                    body = body.child(hstack(12.).child(div().flex_1().child(name)).child(status));
                }
                if state.loading {
                    body = body.child("Loading workflows…");
                }
            }
            Report::Charts(c) => {
                body = body.child("GitHub doesn't let other apps read the charts saved on github.com.");
                let state = hub(cx).read(cx).engine.page_state(self.account, &self.last_items_key);
                if let Some(e) = &state.error {
                    body = body.child(refused::failed(self.account, e, Octicon::Alert, cx));
                }
                if state.loading {
                    body = body.child("Loading items…");
                }
                if let Some(total) = self.items_total {
                    let missing = total.saturating_sub(self.items.len() as u64);
                    let loaded = self.items.len();
                    let rest = if missing > 0 { format!(" · {missing} missing") } else { String::new() };
                    if loaded > 0 || (!state.loading && state.error.is_none()) {
                        body = body.child(format!("{loaded} loaded items in this view{rest}"));
                    }
                    if !self.items.is_empty() {
                        if !c.axes.by.is_empty() {
                            body = body
                                .child(subheading("Items by field"))
                                .child(
                                    hstack(8.)
                                        .flex_wrap()
                                        .child(self.axis_menu(c, false, cx))
                                        .child(self.axis_menu(c, true, cx)),
                                )
                                .child("An item counts once for each label or assignee when grouped by those fields.");
                            if c.pages > 1 {
                                let mut row =
                                    hstack(8.).child(format!("Split groups · page {} of {}", c.page + 1, c.pages));
                                for (label, page) in [("Previous", c.page.checked_sub(1)), ("Next", Some(c.page + 1))] {
                                    if let Some(page) = page.filter(|i| *i < c.pages) {
                                        row = row.child(Button::new(label).label(label).on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                if let Some(Report::Charts(c)) = &mut this.report {
                                                    c.page = page;
                                                    this.refresh_report(None, cx);
                                                    cx.notify();
                                                }
                                            },
                                        )));
                                    }
                                }
                                body = body.child(row);
                            }
                            body = body.child(c.counts.clone());
                        } else {
                            body = body.child("No supported grouping field is available.")
                        }
                        body = body.child(subheading("Closed per week · last 12 weeks (UTC)")).child(c.weeks.clone());
                    }
                } else if !state.loading && state.error.is_none() {
                    body = body.child("Item counts unavailable.");
                }
            }
        }
        div()
            .id("project-report")
            .size_full()
            .track_focus(&self.focus)
            .overflow_y_scroll()
            .child(page_column(w).py(px(24.)).child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use serde_json::json;
    #[test]
    fn stacked_bars_count_every_label_and_the_missing_group() {
        let items: Vec<Item> = serde_json::from_value(json!([
        {"content":{"repository":{"nameWithOwner":"o/r"},"labels":{"nodes":[{"name":"bug"},{"name":"docs"}]}}},
        {"content":{"repository":{"nameWithOwner":"o/r"},"labels":null}},
        {"content":{"repository":{"nameWithOwner":"o/s"},"labels":{"nodes":[{"name":"bug"}]}}}
        ]))
        .unwrap();
        let field = |t: &str| Field { id: t.into(), name: t.into(), data_type: t.into(), ..Default::default() };
        let (data, _) = counts(&items, &field("REPOSITORY"), Some(&field("LABELS")), 0);
        assert_eq!(data.series.len(), 3);
        assert_eq!(data.series[0].values, [1., 1.]);
        assert_eq!(data.series[1].values, [1., 0.]);
        assert_eq!(data.series[2].values, [1., 0.]);
        assert_eq!(counts(&items, &field("REPOSITORY"), None, 0).0.series[0].values, [2., 1.]);
        assert_eq!(tint(Some("PINK"), 0), Tint::Pink);
    }
    #[test]
    fn monday_begins_a_new_week_and_future_dates_do_not_count() {
        let items: Vec<Item> = ["2025-12-21", "2025-12-22", "2026-03-08", "2026-03-09", "2026-03-10", ""]
            .iter()
            .map(|s| serde_json::from_value(json!({"content":{"closedAt":s}})).unwrap())
            .collect();
        let d = weekly(&items, dates::parse_day("2026-03-09").unwrap());
        assert_eq!(d.labels.len(), 12);
        assert_eq!(d.labels[0].as_ref(), "2025-12-22");
        assert_eq!(d.series[0].values, [1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 1., 1.]);
    }
}
