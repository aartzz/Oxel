//! One advisory from GitHub's global advisory database.

use std::{collections::HashSet, rc::Rc};

use github::security::{Advisory, AdvisoryVulnerability};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use sync::{Priority, Want, advisories as wants};
use ui::{ActiveLook, Octicon, color, octicon, time};

use super::severity_tag;
use crate::{
    Gap, Page, Route,
    bits::{gutter, heading, hstack, leads_to, page_row, strong, vstack},
    code::Refresh,
    content::{Draw, Fold, OnFold},
    hub,
    insights::{Part, Tries, boxed, missing, start},
    leave,
    repos::small_note,
};

/// Formats an EPSS probability (`0.0..=1.0`) as a short percentage string.
pub(super) fn format_epss(percentage: f64) -> String {
    let pct = percentage * 100.;
    if pct >= 10. { format!("{pct:.0}%") } else { format!("{pct:.1}%") }
}

/// Draws a table of affected packages shared by database and repository advisory pages.
pub(super) fn affected_table(vulns: &[AdvisoryVulnerability], cx: &App) -> Option<Div> {
    if vulns.is_empty() {
        return None;
    }
    let p = cx.palette();
    let header = hstack(12.)
        .px(px(16.))
        .py(px(8.))
        .bg(color(p.bg_muted))
        .border_b_1()
        .border_color(color(p.border_muted))
        .text_size(px(12.))
        .text_color(color(p.fg_muted))
        .child(div().flex_1().min_w_0().child("Package"))
        .child(div().w(px(160.)).flex_none().child("Affected"))
        .child(div().w(px(140.)).flex_none().child("Patched"));

    let rows = vulns.iter().enumerate().map(|(i, v)| {
        let pkg = match (v.package.ecosystem.is_empty(), v.package.name.is_empty()) {
            (false, false) => format!("{} ({})", v.package.name, v.package.ecosystem),
            (true, false) => v.package.name.clone(),
            (false, true) => v.package.ecosystem.clone(),
            (true, true) => "Unknown".into(),
        };
        let range =
            if v.vulnerable_version_range.is_empty() { "None".into() } else { v.vulnerable_version_range.clone() };
        let patched = v
            .first_patched_version
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| v.patched_versions.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or("None")
            .to_string();
        hstack(12.)
            .px(px(16.))
            .py(px(10.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(strong(pkg).flex_1().min_w_0().truncate())
            .child(div().w(px(160.)).flex_none().truncate().child(range))
            .child(div().w(px(140.)).flex_none().truncate().child(patched))
    });

    Some(boxed(cx).child(header).children(rows))
}

pub struct KnownAdvisoryPage {
    account: u64,
    ghsa: String,
    advisory: Option<Rc<Advisory>>,
    blocks: Vec<Block>,
    source: String,
    folds: HashSet<Fold>,
    tries: Tries,
    focus: FocusHandle,
}

impl KnownAdvisoryPage {
    pub fn new(account: u64, ghsa: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            account,
            ghsa,
            advisory: None,
            blocks: Vec::new(),
            source: String::new(),
            folds: HashSet::new(),
            tries: Tries::new(),
            focus: cx.focus_handle(),
        };
        start(&mut this, cx);
        this
    }

    fn want(&self) -> Want {
        wants::known(&self.ghsa)
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.tries.clear();
        hub(cx).read(cx).engine.want(self.account, self.want(), Priority::Now, 0);
        cx.notify();
    }

    fn section(&self, title: &'static str, inner: impl IntoElement, cx: &App) -> Div {
        let p = cx.palette();
        let head = div()
            .px(px(16.))
            .py(px(10.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(strong(title));
        boxed(cx).child(head).child(inner)
    }

    fn description(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.blocks.is_empty() {
            return None;
        }
        let weak = cx.weak_entity();
        let on_fold: OnFold = Rc::new(move |fold, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                cx.notify();
            });
        });
        let room = f32::from(window.viewport_size().width - gutter(window) * 2.);
        let width = (room - 330.).clamp(280., 860.);
        let drawn = Draw::new(self.account, 0, &self.folds, on_fold, width).blocks(&self.blocks, false, None, cx);
        Some(self.section("Description", vstack(12.).p(px(16.)).children(drawn), cx))
    }

    fn references(&self, adv: &Advisory, cx: &App) -> Option<Div> {
        if adv.references.is_empty() {
            return None;
        }
        let p = cx.palette();
        let rows = adv.references.iter().enumerate().map(|(i, url)| {
            let href = url.clone();
            div()
                .id(("known-ref", i))
                .role(Role::Link)
                .aria_label(format!("Open {url}"))
                .px(px(16.))
                .py(px(8.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .truncate()
                .on_click(move |_, _, cx| leave(&href, Gap::Security, cx))
                .child(url.clone())
        });
        Some(self.section("References", vstack(0.).children(rows), cx))
    }

    fn side(&self, adv: &Advisory, cx: &App) -> Div {
        let p = cx.palette();
        let mut items: Vec<Div> = Vec::new();
        let block = |name: &'static str, body: AnyElement| {
            vstack(4.)
                .pt(px(12.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(small_note(name, cx))
                .child(body)
        };

        let mut ids = vec![adv.ghsa_id.clone()];
        if let Some(cve) = adv.cve_id.as_deref().filter(|s| !s.is_empty()) {
            ids.push(cve.to_string());
        }
        items.push(vstack(2.).child(small_note("Identifiers", cx)).children(ids.into_iter().map(|id| div().child(id))));

        if let Some(score) = adv.cvss.score.filter(|s| *s > 0.0) {
            let mut text = format!("{score:.1} of 10");
            if let Some(vec_str) = adv.cvss.vector_string.as_deref().filter(|s| !s.is_empty()) {
                text.push_str(&format!("\n{vec_str}"));
            }
            items.push(block(
                "CVSS",
                vstack(2.).children(text.lines().map(|l| div().child(l.to_string()))).into_any_element(),
            ));
        }

        if let Some(epss) = &adv.epss {
            let text = format!("{} (percentile {})", format_epss(epss.percentage), format_epss(epss.percentile));
            items.push(block("EPSS", div().child(text).into_any_element()));
        }

        if !adv.cwes.is_empty() {
            let list = vstack(2.).children(adv.cwes.iter().map(|c| {
                let line = if c.name.is_empty() { c.cwe_id.clone() } else { format!("{} {}", c.cwe_id, c.name) };
                div().child(line)
            }));
            items.push(block("Weaknesses", list.into_any_element()));
        }

        if !adv.credits.is_empty() {
            let list = vstack(4.).children(adv.credits.iter().map(|c| {
                let login = c.credit_login();
                let kind = c.kind.replace('_', " ");
                let line = if kind.is_empty() { login.to_string() } else { format!("{login} ({kind})") };
                div().child(line)
            }));
            items.push(block("Credits", list.into_any_element()));
        }

        if let Some(src) = adv.source_code_location.as_deref().filter(|s| !s.is_empty()) {
            let href = src.to_string();
            let link = div()
                .id("known-source-link")
                .role(Role::Link)
                .aria_label(format!("Open source {src}"))
                .cursor_pointer()
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .truncate()
                .on_click(move |_, _, cx| leave(&href, Gap::Security, cx))
                .child(src.to_string());
            items.push(block("Source code", link.into_any_element()));
        }

        vstack(12.).children(items)
    }
}

impl Part for KnownAdvisoryPage {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![self.want()]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.advisory = hub(cx).read(cx).saved::<Advisory>(self.account, &self.want());
        let source = self.advisory.as_ref().map(|a| a.description.clone()).unwrap_or_default();
        if source != self.source {
            self.blocks = render::html::parse(&render::preview(&source, false));
            self.source = source;
        }
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Focusable for KnownAdvisoryPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for KnownAdvisoryPage {
    fn title(&self, _: &App) -> SharedString {
        self.ghsa.clone().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Megaphone, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::KnownAdvisory { ghsa: self.ghsa.clone() })
    }
}

impl Render for KnownAdvisoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let back = leads_to(
            hstack(6.)
                .id("back-to-db")
                .aria_label("Advisory database")
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .hover(|s| s.text_color(color(p.fg_link)))
                .child(octicon(Octicon::Megaphone, p.fg_muted).size(px(14.)))
                .child("Advisory database"),
            self.account,
            Route::Advisories { query: String::new() },
        );

        let content: Div = match self.advisory.clone() {
            None => page_row(
                window,
                vstack(12.).child(div().flex().child(back)).child(missing(
                    self,
                    &self.want(),
                    "Advisory not found.",
                    cx,
                )),
            )
            .py(px(16.)),
            Some(adv) => {
                let title = if adv.summary.is_empty() { adv.ghsa_id.clone() } else { adv.summary.clone() };
                let sev = adv.severity.as_deref().filter(|s| !s.is_empty()).map(|s| severity_tag(s, p));
                let score = adv.cvss.score.filter(|s| *s > 0.0).map(|s| small_note(format!("CVSS {s:.1} of 10"), cx));
                let published = adv
                    .published_at
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|d| small_note(format!("Published {}", time::ago(d, time::now())), cx));

                let top = vstack(8.)
                    .child(div().flex().child(back))
                    .child(heading(title))
                    .child(hstack(8.).flex_wrap().children(sev).children(score).children(published));

                let main = vstack(16.)
                    .flex_1()
                    .min_w_0()
                    .children(affected_table(&adv.vulnerabilities, cx))
                    .children(self.description(window, cx))
                    .children(self.references(&adv, cx));
                let side = self.side(&adv, cx);
                let narrow = window.viewport_size().width < px(900.);
                let columns = if narrow {
                    vstack(24.).child(side).child(main)
                } else {
                    hstack(24.).items_start().child(main).child(side.flex_none().w(px(280.)))
                };
                page_row(window, vstack(16.).child(top).child(columns)).py(px(16.)).pb(px(32.))
            }
        };

        div()
            .id("known-advisory-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn formats_epss_percentages() {
        assert_eq!(format_epss(0.8742), "87%");
        assert_eq!(format_epss(0.023), "2.3%");
    }
}
