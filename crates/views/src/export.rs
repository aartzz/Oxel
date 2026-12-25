//! The button beside a list that saves all of its results as CSV or Markdown.

use std::{collections::HashSet, fmt::Write as _};

use github::models::{Issue, SearchPage};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, wants};
use ui::{ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, color};

use crate::{
    bits::{grouped, hstack},
    hub,
    search::repo_of,
};

const PER_PAGE: u64 = 50;
/// GitHub's search ends there.
const MOST: u64 = 1_000;
/// Answers this young are taken as they are, so that a second try goes on where the first one stopped.
const FRESH: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Csv,
    Markdown,
}

impl Format {
    fn write(self, rows: &[Issue]) -> String {
        match self {
            Self::Csv => csv(rows),
            Self::Markdown => markdown(rows),
        }
    }
}

const HEAD: [&str; 12] = [
    "Repository",
    "Number",
    "Title",
    "State",
    "Author",
    "Labels",
    "Assignees",
    "Milestone",
    "Comments",
    "Created",
    "Updated",
    "Link",
];

fn state(item: &Issue) -> &'static str {
    let pull = item.pull_request.as_ref();
    match item.state.as_str() {
        _ if pull.is_some_and(|pull| pull.merged_at.is_some()) => "merged",
        "open" if item.draft => "draft",
        "open" => "open",
        _ => "closed",
    }
}

fn cells(item: &Issue) -> [String; 12] {
    let names = |names: Vec<&str>| names.join(", ");
    [
        repo_of(&item.repository_url).into(),
        item.number.to_string(),
        item.title.clone(),
        state(item).into(),
        item.user.as_ref().map_or("ghost", |user| &user.login).into(),
        names(item.labels.iter().map(|label| label.name.as_str()).collect()),
        names(item.assignees.iter().map(|user| user.login.as_str()).collect()),
        item.milestone.as_ref().map(|m| m.title.clone()).unwrap_or_default(),
        item.comments.to_string(),
        item.created_at.clone(),
        item.updated_at.clone(),
        item.html_url.clone(),
    ]
}

/// Strangers write titles, and spreadsheets run a cell that starts with one of these as a formula. An apostrophe
/// makes it text. Where a semicolon separates cells, one inside the text starts a new cell too, quoted or not.
fn harmless(text: &str) -> String {
    let (mut out, mut begins) = (String::new(), true);
    for c in text.chars() {
        if begins && "=+-@＝＋－＠".contains(c) {
            out.push('\'');
        }
        let ends = matches!(c, ';' | '\t' | '\r' | '\n');
        begins = ends || (begins && (c.is_whitespace() || c.is_control() || "\"'\u{feff}\u{200b}".contains(c)));
        out.push(c);
    }
    out
}

fn csv(rows: &[Issue]) -> String {
    let line = |cells: [String; 12]| {
        let cells = cells.map(|cell| format!("\"{}\"", harmless(&cell).replace('"', "\"\"")));
        cells.join(",") + "\r\n"
    };
    // Without the mark at the start Excel reads umlauts wrong.
    std::iter::once(HEAD.map(String::from))
        .chain(rows.iter().map(cells))
        .fold("\u{feff}".into(), |out, row| out + &line(row))
}

/// Text that shows as it is, and mentions nobody when it's pasted into a comment.
fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\r' | '\n' => out.push(' '),
            '@' => out.push_str("@\u{200b}"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '\\' | '|' | '`' | '*' | '_' | '[' | ']' | '~' | '$' | '!' => out.extend(['\\', c]),
            _ => out.push(c),
        }
    }
    out
}

fn markdown(rows: &[Issue]) -> String {
    let mut out = String::from(
        "| Title | State | Author | Labels | Assignees | Milestone |\n| --- | --- | --- | --- | --- | --- |\n",
    );
    for item in rows {
        let [repo, number, title, state, author, labels, assignees, milestone, ..] = cells(item).map(|c| plain(&c));
        let link = item.html_url.replace([' ', '(', ')', '|', '<', '>'], "");
        let _ = writeln!(
            out,
            "| [{repo}#{number}]({link}) {title} | {state} | {author} | {labels} | {assignees} | {milestone} |"
        );
    }
    out
}

/// One export that is under way.
struct Run {
    search: (String, String),
    format: Format,
    to: std::path::PathBuf,
    rows: Vec<Issue>,
    seen: HashSet<u64>,
    page: u64,
    total: u64,
}

impl Run {
    fn want(&self) -> Want {
        wants::search(&self.search.0, &self.search.1, self.page)
    }

    /// Whether that was the last page.
    fn take(&mut self, page: SearchPage<Issue>) -> bool {
        self.total = page.total_count;
        let ended = page.items.is_empty() || self.page * PER_PAGE >= self.total.min(MOST);
        // Rows move to the next page when something new comes in.
        self.rows.extend(page.items.into_iter().filter(|item| self.seen.insert(item.id)));
        self.page += 1;
        ended
    }

    fn result(&self) -> String {
        let (some, all) = (self.rows.len() as u64, self.total);
        match all {
            _ if some >= all => format!("Saved {}", grouped(some)),
            _ if all > MOST => format!("Saved {} of {}: GitHub gives no more", grouped(some), grouped(all)),
            _ => format!("Saved {} of {}: the list changed meanwhile", grouped(some), grouped(all)),
        }
    }
}

pub struct Export {
    account: u64,
    /// GitHub's text and the order, as `wants::search` takes them.
    search: (String, String),
    run: Option<Run>,
    /// How the last one ended, and whether it failed.
    ended: Option<(SharedString, bool)>,
}

impl Export {
    pub fn new(account: u64, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if let (Change::Page(account, key), Some(run)) = (change, &this.run)
                && *account == this.account
                && *key == run.want().key()
            {
                this.go_on(cx);
            }
        })
        .detach();
        Self { account, search: Default::default(), run: None, ended: None }
    }

    /// What the button is about from now on. An export that is under way keeps its search.
    pub fn about(&mut self, text: String, sort: String, cx: &mut Context<Self>) {
        let search = (text, sort);
        if search != self.search {
            self.search = search;
            self.ended = None;
            cx.notify();
        }
    }

    fn choose(&mut self, format: Format, cx: &mut Context<Self>) {
        let downloads = std::env::home_dir().unwrap_or_default().join("Downloads");
        let name = if format == Format::Csv { "issues.csv" } else { "issues.md" };
        let name = if self.search.0.contains("is:pr") { name.replace("issues", "pull-requests") } else { name.into() };
        let chosen = cx.prompt_for_new_path(&downloads, Some(&name));
        let search = self.search.clone();
        self.ended = None;
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = chosen.await else { return };
            let _ = this.update(cx, |this, cx| this.start(search, format, to, cx));
        })
        .detach();
        cx.notify();
    }

    fn start(&mut self, search: (String, String), format: Format, to: std::path::PathBuf, cx: &mut Context<Self>) {
        self.run = Some(Run { search, format, to, rows: vec![], seen: HashSet::new(), page: 1, total: 0 });
        self.ask(cx);
        self.go_on(cx);
    }

    fn ask(&self, cx: &App) {
        if let Some(run) = &self.run {
            hub(cx).read(cx).engine.want(self.account, run.want(), Priority::Now, FRESH);
        }
    }

    /// Takes the pages that are there, one after the other, and saves the file after the last.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        while let Some(run) = &mut self.run {
            let key = run.want().key();
            let shared = hub(cx).read(cx);
            let state = shared.engine.page_state(self.account, &key);
            if state.loading {
                return;
            }
            if let Some(error) = state.error {
                self.run = None;
                self.ended = Some((format!("Nothing was saved: {error}").into(), true));
                return;
            }
            let Some(page) = shared.store.page_as(self.account, &key).ok().flatten() else { return };
            if run.take(page) {
                return self.save(cx);
            }
            self.ask(cx);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.run.take() else { return };
        cx.spawn(async move |this, cx| {
            let done = run.result();
            let write = async move { std::fs::write(run.to, run.format.write(&run.rows)) };
            let saved = cx.background_executor().spawn(write).await;
            let _ = this.update(cx, |this, cx| {
                this.ended = Some(match saved {
                    Ok(()) => (done.into(), false),
                    Err(e) => (format!("Couldn't save the file: {e}").into(), true),
                });
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Export {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let words = |text: SharedString, tint| {
            div().max_w(px(320.)).truncate().text_size(px(12.)).text_color(color(tint)).child(text)
        };
        let row = hstack(8.).flex_none();
        if let Some(run) = &self.run {
            let (some, all) = (grouped(run.rows.len() as u64), run.total.min(MOST));
            let text = if all == 0 { "Exporting…".into() } else { format!("{some} of {}", grouped(all)) };
            let stop = Button::new("stop-export").ghost().label("Stop").on_click(cx.listener(|this, _, _, cx| {
                this.run = None;
                cx.notify();
            }));
            return row.child(words(text.into(), p.fg_muted)).child(stop);
        }
        let view = cx.weak_entity();
        let button = Button::new("export").icon(Octicon::Download).tooltip("Export this list");
        let button = button.accessibility_label("Export this list").dropdown_menu(move |menu, _, _| {
            let item = |label: &'static str, format| {
                let view = view.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.choose(format, cx));
                })
            };
            menu.item(item("Save as CSV…", Format::Csv)).item(item("Save as Markdown…", Format::Markdown))
        });
        let ended = self.ended.clone();
        row.children(ended.map(|(text, failed)| words(text, if failed { p.fg_danger } else { p.fg_muted })))
            .child(button)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use serde_json::json;

    use super::*;

    fn item(id: u64, title: &str) -> Issue {
        serde_json::from_value(json!({
            "id": id, "number": id, "title": title, "state": "open", "user": {"login": "ada"},
            "repository_url": "https://api.github.com/repos/acme/rocket", "labels": [{"name": "a,b"}, {"name": "=c"}],
            "html_url": format!("https://github.com/acme/rocket/issues/{id}"),
        }))
        .unwrap()
    }

    #[test]
    fn no_cell_is_a_formula() {
        for bad in ["=1+1", "+1", "-1", "@SUM(A1)", " =1", "\t=1", "\u{feff}=1", "\"=1", "＝1", "＠x"] {
            let safe = harmless(bad);
            assert_eq!(safe.replacen('\'', "", 1), bad);
            assert!(safe.trim_start_matches([' ', '\t', '\u{feff}', '"']).starts_with('\''), "{safe}");
        }
        assert_eq!(harmless("a;=1; +b"), "a;'=1; '+b");
        assert_eq!(harmless("a = b - c @d"), "a = b - c @d");
    }

    #[test]
    fn a_csv_quotes_every_cell() {
        let text = csv(&[item(7, "=HYPERLINK(\"x\";\"y\"), ä")]);
        let lines: Vec<_> = text.split_terminator("\r\n").collect();
        assert!(lines[0].starts_with("\u{feff}\"Repository\",\"Number\""));
        assert!(
            lines[1].starts_with(
                "\"acme/rocket\",\"7\",\"'=HYPERLINK(\"\"x\"\";\"\"y\"\"), ä\",\"open\",\"ada\",\"a,b, =c\""
            )
        );
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn markdown_shows_a_title_as_it_is() {
        let text = markdown(&[item(7, "a | b <img> `c` [d](e) @ada\nf")]);
        let row = text.lines().nth(2).unwrap();
        assert!(row.starts_with("| [acme/rocket#7](https://github.com/acme/rocket/issues/7) a \\| b &lt;img> \\`c\\` \\[d\\](e) @\u{200b}ada f | open | ada |"), "{row}");
        assert_eq!(text.lines().count(), 3);
    }

    #[test]
    fn pages_are_put_together() {
        let new = || Run {
            search: Default::default(),
            format: Format::Csv,
            to: "x".into(),
            rows: vec![],
            seen: HashSet::new(),
            page: 1,
            total: 0,
        };
        let page = |ids: std::ops::Range<u64>, total| SearchPage {
            total_count: total,
            incomplete_results: false,
            items: ids.map(|id| item(id, "x")).collect(),
        };
        let mut run = new();
        assert!(!run.take(page(0..50, 80)));
        // One row came again, because a new one pushed it on.
        assert!(run.take(page(49..80, 81)));
        assert_eq!((run.rows.len(), run.result()), (80, "Saved 80 of 81: the list changed meanwhile".into()));
        let mut run = new();
        let asked = (0..40).position(|i| run.take(page(i * 50..i * 50 + 50, 34_000)));
        assert_eq!((asked, run.result()), (Some(19), "Saved 1,000 of 34,000: GitHub gives no more".into()));
        assert!(new().take(page(0..0, 0)));
    }

    /// Saves pages of 50 as GitHub's answers, and exports them to the file that is chosen.
    fn export(
        dir: &std::path::Path,
        pages: &[std::ops::Range<u64>],
        total: u64,
        cx: &mut TestAppContext,
    ) -> Entity<Export> {
        let store = std::sync::Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
        store.save_account(&github::models::User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        for (i, ids) in pages.iter().enumerate() {
            let items: Vec<_> = ids.clone().map(|id| item(id, "Launch")).collect();
            let key = wants::search("is:pr", "created", i as u64 + 1).key();
            store.save_page(1, &key, &json!({"total_count": total, "items": items}).to_string(), None, None).unwrap();
        }
        crate::code::testing::start(store, dir, cx);
        let view = cx.update(|cx| cx.new(|cx| Export::new(1, cx)));
        view.update(cx, |view, cx| {
            view.about("is:pr".into(), "created".into(), cx);
            view.choose(Format::Csv, cx);
        });
        view
    }

    #[gpui_kit::test]
    fn all_pages_reach_the_file(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let view = export(dir.path(), &[0..50, 50..100, 100..120], 120, cx);
        let to = dir.path().join("list.csv");
        cx.simulate_new_path_selection(|_| Some(to.clone()));
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&to).unwrap().lines().count(), 121);
        view.read_with(cx, |view, _| assert_eq!(view.ended, Some(("Saved 120".into(), false))));
    }

    #[gpui_kit::test]
    fn cancel_and_a_missing_page_leave_no_file(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let view = export(dir.path(), std::slice::from_ref(&(0..50)), 120, cx);
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert!(view.run.is_none() && view.ended.is_none()));
        let to = dir.path().join("list.csv");
        view.update(cx, |view, cx| view.start(view.search.clone(), Format::Csv, to.clone(), cx));
        cx.run_until_parked();
        assert!(!to.exists());
        view.read_with(cx, |view, _| assert!(view.ended.as_ref().is_none_or(|(_, failed)| *failed)));
    }
}
