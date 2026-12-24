//! GitHub's global advisory database: search, filter menus and list.

use std::rc::Rc;

use github::security::Advisory;
use gpui_kit::{prelude::*, *};
use sync::{Priority, Want, advisories as wants};
use ui::{
    ActiveLook, Button, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Scrollbar, color, octicon,
    time,
};

use super::severity_tag;
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, leads_to, list_box, page_column, strong, vstack},
    code::Refresh,
    hub,
    insights::{Part, Tries, missing, start},
    terms,
};

const ROW: f32 = 60.;

const ECOSYSTEMS: [&str; 9] = ["npm", "pip", "rust", "go", "maven", "rubygems", "nuget", "composer", "actions"];
const SEVERITIES: [&str; 4] = ["critical", "high", "medium", "low"];
const TYPES: [&str; 3] = ["reviewed", "unreviewed", "malware"];

/// Formats the metadata line under an advisory summary: `GHSA · CVE · ecosystem/package · published ago`.
fn row_subtitle(advisory: &Advisory, now: i64) -> String {
    let mut parts = Vec::new();
    if !advisory.ghsa_id.is_empty() {
        parts.push(advisory.ghsa_id.clone());
    }
    if let Some(cve) = advisory.cve_id.as_deref().filter(|s| !s.is_empty()) {
        parts.push(cve.to_string());
    }
    if let Some(first) = advisory.vulnerabilities.first() {
        let pkg = match (first.package.ecosystem.is_empty(), first.package.name.is_empty()) {
            (false, false) => format!("{}/{}", first.package.ecosystem, first.package.name),
            (true, false) => first.package.name.clone(),
            (false, true) => first.package.ecosystem.clone(),
            (true, true) => String::new(),
        };
        if !pkg.is_empty() {
            parts.push(pkg);
        }
    }
    if let Some(date) = advisory.published_at.as_deref().filter(|s| !s.is_empty()) {
        let ago = time::ago(date, now);
        if !ago.is_empty() {
            parts.push(format!("published {ago}"));
        }
    }
    parts.join(" · ")
}

/// Replaces or clears a `key:value` qualifier in the database search query.
fn with_filter(query: &str, key: &str, value: Option<&str>) -> String {
    let next = match value {
        Some(v) if !v.is_empty() => vec![format!("{key}:{v}")],
        _ => Vec::new(),
    };
    terms::set(query, key, &next)
}

pub struct AdvisoryDatabasePage {
    account: u64,
    query: String,
    input: Entity<InputState>,
    advisories: Option<Rc<Vec<Advisory>>>,
    tries: Tries,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl AdvisoryDatabasePage {
    pub fn new(account: u64, query: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search advisories (ecosystem:npm severity:high package GHSA CVE)")
                .default_value(query.clone())
        });
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let next = input.read(cx).value().trim().to_string();
                this.apply_query(next, cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            query,
            input,
            advisories: None,
            tries: Tries::new(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        start(&mut this, cx);
        this
    }

    fn want(&self) -> Want {
        wants::database(&self.query)
    }

    fn apply_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query = query;
        self.reload(cx);
        let want = self.want();
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, super::FRESH);
        cx.notify();
    }

    fn set_filter(&mut self, key: &str, value: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.input.read(cx).value().to_string();
        let next = with_filter(&current, key, value);
        self.input.update(cx, |input, cx| input.set_value(next.clone(), window, cx));
        self.apply_query(next, cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.tries.clear();
        hub(cx).read(cx).engine.want(self.account, self.want(), Priority::Now, 0);
        cx.notify();
    }

    fn filter_menu(
        &self,
        id: &'static str,
        title: &'static str,
        key: &'static str,
        options: &'static [&'static str],
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let current = terms::values(&self.query, key).pop().unwrap_or_default();
        let label = if current.is_empty() { title.to_string() } else { format!("{title}: {current}") };
        let view = cx.weak_entity();
        Button::new(id).small().label(label).dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
            let clear = view.clone();
            menu = menu.item(PopupMenuItem::new("Any").checked(current.is_empty()).on_click(move |_, window, cx| {
                let _ = clear.update(cx, |this, cx| this.set_filter(key, None, window, cx));
            }));
            for &opt in options {
                let pick = view.clone();
                menu = menu.item(PopupMenuItem::new(opt).checked(current.eq_ignore_ascii_case(opt)).on_click(
                    move |_, window, cx| {
                        let _ = pick.update(cx, |this, cx| this.set_filter(key, Some(opt), window, cx));
                    },
                ));
            }
            menu
        })
    }

    fn row(&self, index: usize, advisory: &Advisory, now: i64, cx: &App) -> AnyElement {
        let p = cx.palette();
        let sev = advisory.severity.as_deref().filter(|s| !s.is_empty()).map(|s| severity_tag(s, p));
        let title_text = if advisory.summary.is_empty() { advisory.ghsa_id.clone() } else { advisory.summary.clone() };
        let subtitle = row_subtitle(advisory, now);
        let row = hstack(10.)
            .id(("db-advisory", index))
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
                    .child(strong(title_text.clone()).min_w_0().truncate())
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(subtitle)),
            );
        if advisory.ghsa_id.is_empty() {
            row.into_any_element()
        } else {
            leads_to(
                row.aria_label(format!("Open {title_text}")),
                self.account,
                Route::KnownAdvisory { ghsa: advisory.ghsa_id.clone() },
            )
            .into_any_element()
        }
    }
}

impl Part for AdvisoryDatabasePage {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![self.want()]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.advisories = hub(cx).read(cx).saved::<Vec<Advisory>>(self.account, &self.want());
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Focusable for AdvisoryDatabasePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AdvisoryDatabasePage {
    fn title(&self, _: &App) -> SharedString {
        "Advisory database".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Megaphone, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Advisories { query: self.query.clone() })
    }
}

impl Render for AdvisoryDatabasePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let search =
            Input::new(&self.input).aria_label("Search advisory database").prefix(octicon(Octicon::Search, p.fg_muted));
        let menus = hstack(8.)
            .flex_wrap()
            .child(self.filter_menu("db-ecosystem", "Ecosystem", "ecosystem", &ECOSYSTEMS, cx))
            .child(self.filter_menu("db-severity", "Severity", "severity", &SEVERITIES, cx))
            .child(self.filter_menu("db-type", "Type", "type", &TYPES, cx));

        let want = self.want();
        let list: AnyElement = match &self.advisories {
            None => missing(self, &want, "No advisories found.", cx),
            Some(items) if items.is_empty() => list_box(EMPTY_LIST, p)
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(p.fg_muted))
                .child(strong("No advisories match this search."))
                .into_any_element(),
            Some(items) => {
                let (items, now) = (items.clone(), time::now());
                let count = items.len();
                let drawn = uniform_list(
                    "advisory-database-list",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| this.row(i, &items[i], now, cx)).collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full();
                list_box(count as f32 * ROW, p)
                    .child(div().relative().flex_1().min_h_0().child(drawn).child(Scrollbar::vertical(&self.scroll)))
                    .into_any_element()
            }
        };

        let content = page_column(window)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(16.))
            .child(heading("Advisory database"))
            .child(search)
            .child(menus)
            .child(list);

        div()
            .id("advisory-database-page")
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

    use github::security::{AdvisoryVulnerability, AlertPackage};

    use super::*;

    #[test]
    fn formats_database_row_subtitle() {
        let now = time::parse("2026-12-24T12:00:00Z").unwrap();
        let adv = Advisory {
            ghsa_id: "GHSA-35jh-r3h4-6jhm".into(),
            cve_id: Some("CVE-2021-23337".into()),
            published_at: Some("2026-12-22T12:00:00Z".into()),
            vulnerabilities: vec![AdvisoryVulnerability {
                package: AlertPackage { ecosystem: "npm".into(), name: "lodash".into() },
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(row_subtitle(&adv, now), "GHSA-35jh-r3h4-6jhm · CVE-2021-23337 · npm/lodash · published 2 days ago");
    }

    #[test]
    fn updates_filter_terms_in_query() {
        assert_eq!(with_filter("lodash", "ecosystem", Some("npm")), "lodash ecosystem:npm");
        assert_eq!(with_filter("ecosystem:rust lodash", "ecosystem", Some("npm")), "ecosystem:npm lodash");
        assert_eq!(with_filter("ecosystem:rust lodash", "ecosystem", None), "lodash");
    }
}
