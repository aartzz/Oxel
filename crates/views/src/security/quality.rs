//! What GitHub says about the quality of the code.

use github::{
    models::Repository,
    security::{QualityFinding, severity_rank},
};
use gpui_kit::{prelude::*, *};
use sync::{Want, code, security as wants};
use ui::{ActiveLook, color};

use super::{list_is_off, may_see, severity_tag};
use crate::{
    Route,
    bits::{hstack, leads_to, vstack},
    hub,
    insights::{Part, Tries, boxed, missing, scrolled, start},
};

fn sort_findings(findings: &[QualityFinding]) -> Vec<QualityFinding> {
    let mut out: Vec<QualityFinding> =
        findings.iter().filter(|f| f.state.is_empty() || f.state.eq_ignore_ascii_case("open")).cloned().collect();
    out.sort_by(|a, b| {
        severity_rank(&b.severity)
            .cmp(&severity_rank(&a.severity))
            .then_with(|| a.location.path.cmp(&b.location.path))
            .then_with(|| a.location.start_line.cmp(&b.location.start_line))
    });
    out
}

fn rule_title(finding: &QualityFinding) -> &str {
    if !finding.rule.name.is_empty() { &finding.rule.name } else { &finding.rule.id }
}

fn location_label(path: &str, line: u64) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    Some(if line > 0 { format!("{path}:{line}") } else { path.to_string() })
}

fn file_route(repo: &str, rev: &str, path: &str, line: u64) -> Route {
    let (repo, rev, path) = (repo.to_string(), rev.to_string(), path.to_string());
    if line > 0 {
        let at = line as usize;
        Route::Lines { repo, rev, path, from: at, to: at }
    } else {
        Route::Code { repo, rev, path }
    }
}

fn calm_box(text: &'static str, cx: &App) -> Div {
    boxed(cx).p(px(24.)).text_size(px(14.)).text_color(color(cx.palette().fg_muted)).child(text)
}

pub struct Quality {
    account: u64,
    repo: String,
    findings: Option<Vec<QualityFinding>>,
    default_branch: String,
    tries: Tries,
}

impl Quality {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self { account, repo, findings: None, default_branch: String::new(), tries: Tries::new() };
        start(&mut this, cx);
        this
    }
}

impl Part for Quality {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![wants::quality(&self.repo), code::repository(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let want = wants::quality(&self.repo);
        self.findings = hub.saved::<Vec<QualityFinding>>(self.account, &want).map(|list| sort_findings(&list));
        if let Some(meta) = hub.saved::<Repository>(self.account, &code::repository(&self.repo)) {
            self.default_branch = meta.default_branch.clone();
        }
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Quality {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = wants::quality(&self.repo);
        let Some(findings) = &self.findings else {
            let sees = may_see(self.account, &self.repo, cx) == Some(true);
            let error = hub(cx).read(cx).engine.page_state(self.account, &want.key()).error;
            if error.as_deref().is_some_and(|error| list_is_off(error, sees)) {
                return scrolled("security-quality", calm_box("Code quality is turned off for this repository.", cx));
            }
            return scrolled("security-quality", missing(self, &want, "No findings.", cx));
        };
        if findings.is_empty() {
            return scrolled("security-quality", calm_box("No findings.", cx));
        }
        let p = cx.palette();
        let rows = findings.iter().enumerate().map(|(i, finding)| {
            let tag = (!finding.severity.is_empty()).then(|| severity_tag(&finding.severity, p));
            let title = div()
                .flex_1()
                .min_w_0()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(rule_title(finding).to_string());
            let message = (!finding.message.is_empty())
                .then(|| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(finding.message.clone()));
            let location = location_label(&finding.location.path, finding.location.start_line).map(|label| {
                let route =
                    file_route(&self.repo, &self.default_branch, &finding.location.path, finding.location.start_line);
                let link = div()
                    .id(("quality-file", i))
                    .aria_label(format!("Open {label}"))
                    .text_size(px(12.))
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .child(label);
                div().flex().child(leads_to(link, self.account, route))
            });
            vstack(4.)
                .px(px(16.))
                .py(px(12.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(hstack(8.).children(tag).child(title))
                .children(message)
                .children(location)
        });
        scrolled("security-quality", boxed(cx).children(rows))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::security::{QualityLocation, QualityRule};

    use super::*;

    fn finding(state: &str, severity: &str, name: &str, id: &str, path: &str, line: u64) -> QualityFinding {
        QualityFinding {
            state: state.into(),
            severity: severity.into(),
            rule: QualityRule { id: id.into(), name: name.into(), ..Default::default() },
            location: QualityLocation { path: path.into(), start_line: line },
            ..Default::default()
        }
    }

    #[test]
    fn filters_open_and_sorts_by_severity_then_path() {
        let list = vec![
            finding("dismissed", "critical", "Ignored", "r0", "a.rs", 1),
            finding("open", "warning", "Warn B", "r1", "src/b.rs", 10),
            finding("", "error", "Error", "r2", "src/z.rs", 5),
            finding("open", "warning", "Warn A", "r3", "src/a.rs", 20),
            finding("fixed", "high", "Fixed", "r4", "a.rs", 2),
        ];
        let sorted = sort_findings(&list);
        let ids: Vec<&str> = sorted.iter().map(|f| f.rule.id.as_str()).collect();
        assert_eq!(ids, vec!["r2", "r3", "r1"]);
    }

    #[test]
    fn falls_back_to_rule_id_and_formats_location() {
        let named = finding("open", "warning", "High complexity", "rust/complex", "src/lib.rs", 42);
        let unnamed = finding("open", "warning", "", "rust/unused", "src/lib.rs", 0);
        assert_eq!(rule_title(&named), "High complexity");
        assert_eq!(rule_title(&unnamed), "rust/unused");

        assert_eq!(location_label("src/lib.rs", 42).as_deref(), Some("src/lib.rs:42"));
        assert_eq!(location_label("src/lib.rs", 0).as_deref(), Some("src/lib.rs"));
        assert_eq!(location_label("", 42), None);

        assert_eq!(
            file_route("acme/rocket", "main", "src/lib.rs", 42),
            Route::Lines {
                repo: "acme/rocket".into(),
                rev: "main".into(),
                path: "src/lib.rs".into(),
                from: 42,
                to: 42,
            }
        );
        assert_eq!(
            file_route("acme/rocket", "main", "src/lib.rs", 0),
            Route::Code { repo: "acme/rocket".into(), rev: "main".into(), path: "src/lib.rs".into() }
        );
    }
}
