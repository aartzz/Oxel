//! The repository's own security advisories.

use github::{
    models::Repository,
    security::{Advisory, AdvisoryVulnerability},
};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use sync::{Want, code, repo_settings::Guard, security as wants};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon, time};

use super::severity_tag;
use crate::{
    Route,
    bits::{hstack, leads_to, vstack},
    hub,
    insights::{Part, Tries, boxed, missing, scrolled, start},
};

const MAX_PACKAGES: usize = 3;

fn advisory_date(advisory: &Advisory) -> &str {
    advisory.published_at.as_deref().filter(|s| !s.is_empty()).unwrap_or(&advisory.created_at)
}

fn sort_advisories(advisories: &[Advisory]) -> Vec<Advisory> {
    let mut out = advisories.to_vec();
    out.sort_by(|a, b| {
        let (da, db) = (advisory_date(a), advisory_date(b));
        time::parse(db).cmp(&time::parse(da)).then_with(|| db.cmp(da)).then_with(|| a.ghsa_id.cmp(&b.ghsa_id))
    });
    out
}

fn advisory_meta(advisory: &Advisory, now: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !advisory.ghsa_id.is_empty() {
        parts.push(advisory.ghsa_id.clone());
    }
    if let Some(cve) = advisory.cve_id.as_deref().filter(|s| !s.is_empty()) {
        parts.push(cve.to_string());
    }
    let status = match advisory.state.to_ascii_lowercase().as_str() {
        "draft" => Some("Draft".to_string()),
        "triage" => Some("In triage".to_string()),
        _ => advisory
            .published_at
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|date| time::ago(date, now))
            .filter(|ago| !ago.is_empty())
            .map(|ago| format!("published {ago}")),
    };
    if let Some(status) = status {
        parts.push(status);
    }
    parts.join(" · ")
}

fn format_package(vuln: &AdvisoryVulnerability) -> Option<String> {
    let mut head = String::new();
    if !vuln.package.name.is_empty() {
        head.push_str(&vuln.package.name);
    }
    if !vuln.vulnerable_version_range.is_empty() {
        if !head.is_empty() {
            head.push(' ');
        }
        head.push_str(&vuln.vulnerable_version_range);
    }
    let fixed = vuln
        .first_patched_version
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| vuln.patched_versions.as_deref().filter(|s| !s.is_empty()));
    match (head.is_empty(), fixed) {
        (true, None) => None,
        (true, Some(ver)) => Some(format!("fixed in {ver}")),
        (false, None) => Some(head),
        (false, Some(ver)) => Some(format!("{head} · fixed in {ver}")),
    }
}

fn package_lines(vulns: &[AdvisoryVulnerability]) -> Vec<String> {
    let all: Vec<String> = vulns.iter().filter_map(format_package).collect();
    if all.len() <= MAX_PACKAGES {
        return all;
    }
    let more = all.len() - MAX_PACKAGES;
    let mut lines: Vec<String> = all.into_iter().take(MAX_PACKAGES).collect();
    lines.push(format!("and {more} more"));
    lines
}

pub struct Advisories {
    account: u64,
    repo: String,
    advisories: Option<Vec<Advisory>>,
    is_admin: bool,
    has_push: Option<bool>,
    private_reports: bool,
    tries: Tries,
}

impl Advisories {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            account,
            repo,
            advisories: None,
            is_admin: false,
            has_push: None,
            private_reports: false,
            tries: Tries::new(),
        };
        start(&mut this, cx);
        this
    }
}

impl Part for Advisories {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        let mut all = vec![wants::advisories(&self.repo), code::repository(&self.repo)];
        if self.has_push == Some(false) {
            all.push(Guard::PrivateReports.want(&self.repo));
        }
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub_now = hub(cx).read(cx);
        let want = wants::advisories(&self.repo);
        let saved = hub_now.saved::<Vec<Advisory>>(self.account, &want);
        self.advisories = saved.map(|list| sort_advisories(&list));
        if let Some(meta) = hub_now.saved::<Repository>(self.account, &code::repository(&self.repo)) {
            self.is_admin = meta.permissions.admin;
            self.has_push = Some(meta.permissions.push || meta.permissions.admin);
        }
        let report_want = Guard::PrivateReports.want(&self.repo);
        self.private_reports = hub_now
            .saved::<Value>(self.account, &report_want)
            .and_then(|v| Guard::PrivateReports.is_on(&v))
            .unwrap_or(false);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Advisories {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let db_link = leads_to(
            hstack(6.)
                .id("advisory-database-link")
                .aria_label("Advisory database")
                .text_size(px(12.))
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child(octicon(Octicon::Megaphone, p.fg_link).size(px(14.)))
                .child("Advisory database"),
            self.account,
            Route::Advisories { query: String::new() },
        );
        let action_label = if self.is_admin {
            Some("New draft advisory")
        } else if self.has_push == Some(false) && self.private_reports {
            Some("Report a vulnerability")
        } else {
            None
        };
        let action_btn = action_label.map(|label| {
            let (account, repo) = (self.account, self.repo.clone());
            Button::new("new-advisory").small().primary().label(label).on_click(move |e, _, cx| {
                let background = e.modifiers().secondary(cx);
                hub(cx)
                    .clone()
                    .update(cx, |hub, cx| hub.open(account, Route::NewAdvisory { repo: repo.clone() }, background, cx));
            })
        });
        let top = hstack(12.).justify_between().child(db_link).children(action_btn);

        let want = wants::advisories(&self.repo);
        let body: AnyElement = match &self.advisories {
            None => missing(self, &want, "No advisories published yet.", cx),
            Some(advisories) if advisories.is_empty() => boxed(cx)
                .p(px(24.))
                .text_size(px(14.))
                .text_color(color(p.fg_muted))
                .child("No advisories published yet.")
                .into_any_element(),
            Some(advisories) => {
                let now = time::now();
                let hover_bg = p.control_transparent_bg_hover;
                let rows = advisories.iter().enumerate().map(|(i, advisory)| {
                    let tag = advisory.severity.as_deref().filter(|s| !s.is_empty()).map(|s| severity_tag(s, p));
                    let title_text =
                        if advisory.summary.is_empty() { advisory.ghsa_id.clone() } else { advisory.summary.clone() };
                    let title = div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title_text.clone());
                    let meta = advisory_meta(advisory, now);
                    let meta =
                        (!meta.is_empty()).then(|| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(meta));
                    let packages = package_lines(&advisory.vulnerabilities);
                    let packages = (!packages.is_empty()).then(|| {
                        vstack(2.).children(
                            packages
                                .into_iter()
                                .map(|line| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(line)),
                        )
                    });
                    let mut row = vstack(4.)
                        .id(("advisory-row", i))
                        .px(px(16.))
                        .py(px(12.))
                        .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                        .child(hstack(8.).children(tag).child(title))
                        .children(meta)
                        .children(packages);
                    if !advisory.ghsa_id.is_empty() {
                        row = leads_to(
                            row.aria_label(format!("Open {title_text}")).hover(move |s| s.bg(color(hover_bg))),
                            self.account,
                            Route::Advisory { repo: self.repo.clone(), ghsa: advisory.ghsa_id.clone() },
                        );
                    }
                    row
                });
                boxed(cx).children(rows).into_any_element()
            }
        };
        scrolled("security-advisories", vstack(12.).child(top).child(body))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::security::AlertPackage;

    use super::*;

    fn advisory(ghsa: &str, state: &str, published: Option<&str>, created: &str) -> Advisory {
        Advisory {
            ghsa_id: ghsa.into(),
            state: state.into(),
            published_at: published.map(Into::into),
            created_at: created.into(),
            ..Default::default()
        }
    }

    fn vuln(name: &str, range: &str, fixed: Option<&str>) -> AdvisoryVulnerability {
        AdvisoryVulnerability {
            package: AlertPackage { name: name.into(), ..Default::default() },
            vulnerable_version_range: range.into(),
            first_patched_version: fixed.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn sorts_newest_first_with_missing_dates_last() {
        let list = vec![
            advisory("GHSA-none", "draft", None, ""),
            advisory("GHSA-old", "published", Some("2026-01-01T00:00:00Z"), "2025-12-01T00:00:00Z"),
            advisory("GHSA-draft", "draft", None, "2026-06-01T00:00:00Z"),
            advisory("GHSA-new", "published", Some("2026-10-01T00:00:00Z"), "2026-02-01T00:00:00Z"),
        ];
        let sorted = sort_advisories(&list);
        let ids: Vec<&str> = sorted.iter().map(|a| a.ghsa_id.as_str()).collect();
        assert_eq!(ids, vec!["GHSA-new", "GHSA-draft", "GHSA-old", "GHSA-none"]);
    }

    #[test]
    fn formats_meta_for_published_draft_triage_and_missing_cve() {
        let now = time::parse("2026-12-24T12:00:00Z").unwrap();
        let mut pub_cve = advisory("GHSA-1", "published", Some("2026-12-21T12:00:00Z"), "");
        pub_cve.cve_id = Some("CVE-2026-0001".into());
        assert_eq!(advisory_meta(&pub_cve, now), "GHSA-1 · CVE-2026-0001 · published 3 days ago");

        let pub_no_cve = advisory("GHSA-2", "published", Some("2026-12-21T12:00:00Z"), "");
        assert_eq!(advisory_meta(&pub_no_cve, now), "GHSA-2 · published 3 days ago");

        let draft = advisory("GHSA-3", "draft", None, "2026-12-20T00:00:00Z");
        assert_eq!(advisory_meta(&draft, now), "GHSA-3 · Draft");

        let triage = advisory("GHSA-4", "triage", None, "");
        assert_eq!(advisory_meta(&triage, now), "GHSA-4 · In triage");

        let no_date = advisory("GHSA-5", "published", None, "");
        assert_eq!(advisory_meta(&no_date, now), "GHSA-5");
    }

    #[test]
    fn limits_packages_to_three_and_counts_rest() {
        let five = vec![
            vuln("alpha", ">= 1.0, < 1.2", Some("1.2")),
            vuln("beta", "< 2.0", None),
            vuln("gamma", ">= 0.1", Some("0.5")),
            vuln("delta", "< 3.0", Some("3.0")),
            vuln("epsilon", "< 4.0", Some("4.0")),
        ];
        assert_eq!(
            package_lines(&five),
            vec!["alpha >= 1.0, < 1.2 · fixed in 1.2", "beta < 2.0", "gamma >= 0.1 · fixed in 0.5", "and 2 more",]
        );
        assert_eq!(package_lines(&five[..3]).len(), 3);
    }
}
