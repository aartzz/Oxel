//! Test results in JUnit's XML, which most test runners can write.

use roxmltree::{Document, Node, ParsingOptions};

const MAX_FAILURES: usize = 10_000;
const MAX_FIELD_BYTES: usize = 16_384;

fn cap(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= MAX_FIELD_BYTES {
        trimmed.into()
    } else {
        format!("{}…", &trimmed[..trimmed.floor_char_boundary(MAX_FIELD_BYTES)])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Failure {
    /// Suite or class and the test's name.
    pub name: String,
    pub message: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub passed: usize,
    pub skipped: usize,
    pub failures: Vec<Failure>,
}

impl Report {
    /// `None` if this isn't JUnit's XML.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim_start_matches('\u{feff}');
        let options = ParsingOptions { allow_dtd: false, nodes_limit: 200_000, ..Default::default() };
        let xml = Document::parse_with_options(text, options).ok()?;
        if !matches!(xml.root_element().tag_name().name(), "testsuites" | "testsuite") {
            return None;
        }
        let mut report = Self::default();
        for case in xml.descendants().filter(|n| n.has_tag_name("testcase")) {
            let child = |name: &str| case.children().find(|n: &Node| n.tag_name().name() == name);
            if let Some(failed) = child("failure").or_else(|| child("error")) {
                if report.failures.len() < MAX_FAILURES {
                    let class = case.attribute("classname").unwrap_or_default();
                    let name = case.attribute("name").unwrap_or_default();
                    let full = if class.is_empty() { name.into() } else { format!("{class} › {name}") };
                    report.failures.push(Failure {
                        name: cap(&full),
                        message: cap(failed.attribute("message").unwrap_or_default()),
                        detail: cap(failed.text().unwrap_or_default()),
                    });
                }
            } else if child("skipped").is_some() {
                report.skipped += 1;
            } else {
                report.passed += 1;
            }
        }
        Some(report)
    }

    pub fn add(&mut self, other: Self) {
        self.passed += other.passed;
        self.skipped += other.skipped;
        self.failures.extend(other.failures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_failed() {
        let report = Report::parse(
            r#"<?xml version="1.0"?><testsuites><testsuite name="s">
            <testcase classname="guidance" name="turns"/>
            <testcase name="later"><skipped/></testcase>
            <testcase classname="burn" name="backs off"><failure message="left &lt;= right">at x.rs:8
  more</failure></testcase>
            <testcase name="crash"><error/></testcase></testsuite></testsuites>"#,
        )
        .unwrap();
        assert_eq!((report.passed, report.skipped, report.failures.len()), (1, 1, 2));
        assert_eq!(report.failures[0].name, "burn › backs off");
        assert_eq!(report.failures[0].message, "left <= right");
        assert!(report.failures[0].detail.starts_with("at x.rs:8"));
        assert_eq!(report.failures[1], Failure { name: "crash".into(), ..Default::default() });
    }

    #[test]
    fn other_xml_is_no_report() {
        assert_eq!(Report::parse("<project/>"), None);
        assert_eq!(Report::parse("no xml"), None);
        assert_eq!(Report::parse("<!DOCTYPE x [<!ENTITY a \"b\">]><testsuite/>"), None);
    }
}
