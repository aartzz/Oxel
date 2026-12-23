//! "Cite this repository": what a `CITATION.cff` says, as APA and as BibTeX.

use gpui_kit::{prelude::*, *};
use serde::Deserialize;
use sync::code as wants;
use ui::{Button, ButtonVariants, DropdownMenu, Octicon, menu_item};

use super::{CodePage, max_age_for};
use crate::hub;

/// A person has the names, an organization has `name`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Author {
    family_names: Option<String>,
    given_names: Option<String>,
    name: Option<String>,
}

/// Numbers and dates may stand there without quotes.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Text {
    Words(String),
    Whole(i64),
    Number(f64),
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Words(text) => f.write_str(text),
            Self::Whole(n) => write!(f, "{n}"),
            Self::Number(n) => write!(f, "{n}"),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(super) struct Citation {
    title: String,
    authors: Vec<Author>,
    version: Option<Text>,
    doi: Option<String>,
    url: Option<String>,
    repository_code: Option<String>,
    date_released: Option<Text>,
    year: Option<Text>,
    /// For a paper: where it appeared.
    journal: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    /// What the authors would rather see cited, such as a paper.
    preferred_citation: Option<Box<Citation>>,
}

impl Author {
    fn initials(&self) -> String {
        let names = self.given_names.as_deref().unwrap_or_default().split_whitespace();
        names.filter_map(|n| n.chars().next()).map(|c| format!("{c}.")).collect::<Vec<_>>().join(" ")
    }

    fn apa(&self) -> Option<String> {
        match (&self.family_names, &self.name) {
            (Some(family), _) if self.initials().is_empty() => Some(family.clone()),
            (Some(family), _) => Some(format!("{family}, {}", self.initials())),
            (None, name) => name.clone(),
        }
    }

    fn bibtex(&self) -> Option<String> {
        match (&self.family_names, &self.given_names, &self.name) {
            (Some(family), Some(given), _) => Some(format!("{family}, {given}")),
            (Some(family), None, _) => Some(family.clone()),
            // Braces keep the name of an organization in one piece.
            (None, _, name) => name.as_ref().map(|name| format!("{{{name}}}")),
        }
    }
}

impl Citation {
    pub(super) fn read(text: &str) -> Option<Self> {
        let mut found: Self = serde_saphyr::from_str(text).ok()?;
        if let Some(better) = found.preferred_citation.take().filter(|c| !c.title.is_empty()) {
            found = *better;
        }
        (!found.title.is_empty()).then_some(found)
    }

    fn year(&self) -> Option<String> {
        let released = self.date_released.as_ref().map(|d| d.to_string());
        self.year.as_ref().map(Text::to_string).or_else(|| released?.get(..4).map(str::to_string))
    }

    fn link(&self) -> Option<String> {
        let doi = self.doi.as_ref().map(|doi| format!("https://doi.org/{doi}"));
        doi.or_else(|| self.url.clone()).or_else(|| self.repository_code.clone())
    }

    fn is_paper(&self) -> bool {
        self.kind.as_deref() == Some("article")
    }

    pub(super) fn apa(&self) -> String {
        let mut people: Vec<String> = self.authors.iter().filter_map(Author::apa).collect();
        let last = people.pop().unwrap_or_default();
        let who = if people.is_empty() { last } else { format!("{}, & {last}", people.join(", ")) };
        let year = self.year().map(|year| format!(" ({year}).")).unwrap_or_default();
        let version = self.version.as_ref().map(|v| format!(" (Version {v})")).unwrap_or_default();
        let kind = match &self.journal {
            Some(journal) => format!(". {journal}"),
            None if self.is_paper() => String::new(),
            None => " [Computer software]".into(),
        };
        let link = self.link().map(|link| format!(" {link}")).unwrap_or_default();
        format!("{who}{year} {}{version}{kind}.{link}", self.title).trim().to_string()
    }

    pub(super) fn bibtex(&self) -> String {
        let word = |text: &str| {
            let words = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
            words.collect::<Vec<_>>().join("_")
        };
        let first = self.authors.first().and_then(|a| a.family_names.as_deref().or(a.name.as_deref()));
        let year = self.year();
        let key: Vec<String> = [first.map(word), Some(word(&self.title)), year.clone()].into_iter().flatten().collect();
        let people: Vec<String> = self.authors.iter().filter_map(Author::bibtex).collect();
        let month = self.date_released.as_ref().and_then(|d| d.to_string().get(5..7)?.parse::<u8>().ok());
        let fields = [
            ("author", (!people.is_empty()).then(|| people.join(" and "))),
            ("doi", self.doi.clone()),
            ("journal", self.journal.clone()),
            ("month", month.map(|m| m.to_string())),
            ("title", Some(format!("{{{}}}", self.title))),
            ("url", self.url.clone().or_else(|| self.repository_code.clone())),
            ("version", self.version.as_ref().map(Text::to_string)),
            ("year", year),
        ];
        let fields = fields.into_iter().filter_map(|(name, value)| Some(format!("  {name} = {{{}}}", value?)));
        let kind = if self.is_paper() { "article" } else { "software" };
        format!("@{kind}{{{},\n{}\n}}", key.join("_"), fields.collect::<Vec<_>>().join(",\n"))
    }
}

impl CodePage {
    pub(super) fn reload_citation(&mut self, rev: &str, cx: &App) {
        self.citation = None;
        if !self.path.is_empty() || !self.finder_files.iter().any(|path| path == "CITATION.cff") {
            return;
        }
        let want = wants::blob_raw(&self.repo, rev, "CITATION.cff");
        let key = want.key();
        if !self.keys.contains(&key) {
            self.want(want, max_age_for(rev), cx);
        }
        let saved = hub(cx).read(cx).store.page(self.account, &key).ok().flatten();
        self.citation = saved.and_then(|saved| Citation::read(&saved.body));
    }

    pub(super) fn cite_button(&self) -> Option<impl IntoElement + use<>> {
        let cite = self.citation.as_ref()?;
        let (apa, bibtex) = (cite.apa(), cite.bibtex());
        let button = Button::new("cite").small().ghost().icon(Octicon::CrossReference).label("Cite this repository");
        Some(button.dropdown_caret(true).dropdown_menu(move |menu, _, _| {
            let copy = |name: &'static str, text: &String| {
                let text = text.clone();
                menu_item(name, Octicon::Copy)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
            };
            menu.item(copy("Copy as APA", &apa)).item(copy("Copy as BibTeX", &bibtex))
        }))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn software_is_cited_as_github_does_it() {
        let text = "cff-version: 1.2.0\ntitle: My Research Software\nversion: 2.0.4\ndoi: 10.5281/zenodo.1234\n\
                    date-released: 2017-12-18\nurl: https://github.com/o/r\nauthors:\n  - family-names: Lisa\n    \
                    given-names: Mona Ann\n  - name: The Bots\n";
        let cite = Citation::read(text).unwrap();
        assert_eq!(
            cite.apa(),
            "Lisa, M. A., & The Bots (2017). My Research Software (Version 2.0.4) [Computer software]. \
             https://doi.org/10.5281/zenodo.1234"
        );
        assert_eq!(
            cite.bibtex(),
            "@software{Lisa_My_Research_Software_2017,\n  author = {Lisa, Mona Ann and {The Bots}},\n  \
             doi = {10.5281/zenodo.1234},\n  month = {12},\n  title = {{My Research Software}},\n  \
             url = {https://github.com/o/r},\n  version = {2.0.4},\n  year = {2017}\n}"
        );
    }

    #[test]
    fn a_paper_goes_before_the_software() {
        let text = "title: Tool\nversion: 1.2\nauthors: []\npreferred-citation:\n  type: article\n  title: The paper\n  \
                    year: 2020\n  journal: Rockets\n  authors:\n    - family-names: Ada\n";
        let cite = Citation::read(text).unwrap();
        assert_eq!(cite.apa(), "Ada (2020). The paper. Rockets.");
        assert!(cite.bibtex().starts_with("@article{Ada_The_paper_2020,"));
        assert!(Citation::read("nothing: here").is_none());
        assert!(Citation::read(": [").is_none());
    }
}
