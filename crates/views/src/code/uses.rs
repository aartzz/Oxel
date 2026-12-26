//! Where a name is defined and used: in this file, and in the clone on this Mac if there is one.
//!
//! Names are compared as text. Two things with the same name can't be told apart, and the panel says so.

use std::{collections::HashMap, ops::Range, rc::Rc};

use async_channel::{Receiver, unbounded};
use git::{Repo, Search};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, Octicon, Palette, Scrollbar, SymbolKind, color, octicon};

use super::{
    clone_search::{self, FoundFile, News, Place, Running},
    code_query::CodeQuery,
    file::FileView,
    outline::kind_word,
};
use crate::{
    Route,
    bits::{grouped, hstack, icon_button, row_height, vstack},
    hub,
};

/// The panel lists so many places at most.
const MOST: usize = 1_000;
/// Files that are parsed to tell definitions from uses. The rest counts as uses.
const PARSED: usize = 200;
/// So much of a line shows.
const CUT: usize = 200;
/// Words that are never looked up, though they aren't colored as keywords everywhere.
const NOT_NAMES: [&str; 10] = ["self", "Self", "this", "super", "true", "false", "null", "nil", "None", "_"];

/// A line with the name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spot {
    /// Counted from 1.
    line: usize,
    text: String,
    hits: Vec<Range<usize>>,
    /// Set where the name is defined.
    kind: Option<SymbolKind>,
}

/// The lines of one file. `found` is `None` for the file on screen.
struct InFile {
    path: String,
    found: Option<FoundFile>,
    lines: Vec<Spot>,
}

/// A row of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Definitions(usize),
    Uses(usize),
    File(usize),
    Line(usize, usize),
}

pub(super) struct Uses {
    pub name: SharedString,
    files: Vec<InFile>,
    rows: Vec<Row>,
    in_clone: bool,
    too_many: bool,
    problem: Option<String>,
    going: bool,
    scroll: UniformListScrollHandle,
    /// Both end when this is dropped.
    _search: Option<(Task<()>, Running)>,
}

impl Uses {
    fn count(&self) -> usize {
        self.files.iter().map(|f| f.lines.len()).sum()
    }

    /// Definitions first, then uses, each by file.
    fn arrange(&mut self) {
        self.rows.clear();
        for wants_definitions in [true, false] {
            let mut rows = vec![];
            let mut count = 0;
            for (f, file) in self.files.iter().enumerate() {
                let fits = |(_, line): &(usize, &Spot)| line.kind.is_some() == wants_definitions;
                let lines: Vec<_> = file.lines.iter().enumerate().filter(fits).map(|(l, _)| Row::Line(f, l)).collect();
                if !lines.is_empty() {
                    count += lines.len();
                    rows.push(Row::File(f));
                    rows.extend(lines);
                }
            }
            if count > 0 {
                self.rows.push(if wants_definitions { Row::Definitions(count) } else { Row::Uses(count) });
                self.rows.extend(rows);
            }
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The names in a line of code. `skip` are parts without any, such as comments, from left to right.
pub(super) fn names_in(text: &str, skip: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut names = vec![];
    let mut from = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (from, is_word(c)) {
            (None, true) => from = Some(at),
            (Some(start), false) => {
                let word = &text[start..at];
                let named = !word.starts_with(|c: char| c.is_numeric()) && !NOT_NAMES.contains(&word);
                if named && !skip.iter().any(|s| s.start < at && start < s.end) {
                    names.push(start..at);
                }
                from = None;
            }
            _ => {}
        }
    }
    names
}

/// Where a name stands in a line as a whole word.
fn hits(text: &str, name: &str) -> Vec<Range<usize>> {
    let alone = |at: &usize| {
        let (before, after) = (&text[..*at], &text[at + name.len()..]);
        !before.ends_with(is_word) && !after.starts_with(is_word)
    };
    text.match_indices(name).map(|(at, _)| at).filter(alone).map(|at| at..at + name.len()).collect()
}

/// A line without what is before its text, and only the part around the name if it's long.
fn shorten(text: &str, hits: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    let first = hits.first().map_or(0, |hit| hit.start);
    let mut from = text.len() - text.trim_start().len();
    if first > from + CUT / 2 {
        from = first - CUT / 4;
    }
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (from + CUT).min(text.len());
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    let inside = hits.iter().filter(|hit| hit.start >= from && hit.end <= to);
    (text[from..to].trim_end().to_string(), inside.map(|hit| hit.start - from..hit.end - from).collect())
}

/// Languages whose files use each other's names.
fn family(language: &str) -> &str {
    match language {
        "typescript" | "tsx" | "javascript" | "svelte" | "astro" => "javascript",
        "c" | "cpp" => "c",
        "java" | "kotlin" | "scala" => "java",
        other => other,
    }
}

/// What the page shows, as the clone calls it. Only a guess: the first that exists is searched.
pub(super) fn revs(rev: &str) -> Vec<String> {
    if rev.is_empty() || rev == "HEAD" {
        return ["origin/HEAD", "origin/main", "origin/master"].map(String::from).to_vec();
    }
    vec![format!("origin/{rev}"), rev.to_string()]
}

/// The lines of a found file, with its definitions marked if `parse` is set.
fn marked(file: FoundFile, name: &str, parse: bool) -> InFile {
    let symbols = if parse { symbols_of(&file) } else { vec![] };
    let lines = file.lines.iter().filter(|line| !line.hits.is_empty()).map(|found| {
        let kind = symbols.iter().find(|s| s.line + 1 == found.line && s.name == name).map(|s| s.kind);
        let (text, hits) = shorten(&found.text, &found.hits);
        Spot { line: found.line, text, hits, kind }
    });
    let lines = lines.collect();
    InFile { path: file.path.clone(), found: Some(file), lines }
}

pub(super) fn symbols_of(file: &FoundFile) -> Vec<ui::Symbol> {
    let Some(language) = ui::language(&file.path).filter(|l| ui::has_symbols(l)) else { return vec![] };
    let bytes = match &file.rev {
        Some(rev) => Repo::open(&file.place.path).and_then(|repo| repo.blob(rev, &file.path)).ok(),
        None => std::fs::read(file.place.path.join(&file.path)).ok(),
    };
    bytes.map(|bytes| ui::symbols(language, &String::from_utf8_lossy(&bytes))).unwrap_or_default()
}

enum Found {
    Files(Vec<InFile>),
    TooMany,
    Problem(String),
}

/// Marks the definitions in what a search finds, off the main thread.
fn mark_all(news: Receiver<News>, name: String, language: &'static str, but: String, cx: &App) -> Receiver<Found> {
    let (tell, found) = unbounded();
    cx.background_spawn(async move {
        let mut parsed = 0;
        while let Ok(news) = news.recv().await {
            let told = match news {
                News::Files(files) => {
                    let related = |path: &str| ui::language(path).is_some_and(|l| family(l) == family(language));
                    let files = files.into_iter().filter(|file| file.path != but && related(&file.path));
                    let files = files.map(|file| {
                        parsed += 1;
                        marked(file, &name, parsed <= PARSED)
                    });
                    Found::Files(files.collect())
                }
                News::TooMany => Found::TooMany,
                News::Problem(problem) => Found::Problem(problem),
            };
            if tell.try_send(told).is_err() {
                return;
            }
        }
    })
    .detach();
    found
}

impl FileView {
    /// The names of a row that can be looked up, once the colors tell them from comments and texts.
    pub(super) fn links_in(
        &self,
        text: &str,
        marks: &[(Range<usize>, HighlightStyle)],
        p: &Palette,
    ) -> Rc<[(Range<usize>, SharedString)]> {
        if self.colors.is_none() || !self.has_names {
            return [].into();
        }
        let plain = [
            p.prettylights_syntax_comment,
            p.prettylights_syntax_string,
            p.prettylights_syntax_string_regexp,
            p.prettylights_syntax_keyword,
        ]
        .map(|hex| Some(color(hex)));
        let skip: Vec<_> = marks.iter().filter(|(_, m)| plain.contains(&m.color)).map(|(at, _)| at.clone()).collect();
        names_in(text, &skip).into_iter().map(|at| (at.clone(), SharedString::from(text[at].to_string()))).collect()
    }

    /// Looks for the places with a name, and shows them in the panel.
    pub(super) fn find_uses(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(language) = ui::language(&self.path) else { return };
        let defined = self.outline.symbols.iter().filter(|s| s.name == name).map(|s| (s.line, s.kind));
        let defined: HashMap<_, _> = defined.collect();
        let here = self.lines.iter().enumerate().filter_map(|(line, text)| {
            let hits = hits(text, name);
            if hits.is_empty() {
                return None;
            }
            let (text, hits) = shorten(text, &hits);
            Some(Spot { line: line + 1, text, hits, kind: defined.get(&line).copied() })
        });
        let lines: Vec<_> = here.take(MOST).collect();
        let place = hub(cx).read(cx).clone_of(&self.repo).map(|c| Place { revs: revs(&self.rev), ..Place::of(c) });
        let in_clone = place.is_some();
        let search = place.map(|place| {
            let search = Search { text: name.into(), words: true, case: true, ..Search::default() };
            let (news, running) = clone_search::start(vec![place], search, CodeQuery::default(), cx);
            let found = mark_all(news, name.into(), language, self.path.clone(), cx);
            let task = cx.spawn(async move |this, cx| {
                while let Ok(found) = found.recv().await {
                    if this.update(cx, |this, cx| this.take_uses(found, cx)).is_err() {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    if let Some(uses) = &mut this.outline.uses {
                        uses.going = false;
                    }
                    cx.notify();
                });
            });
            (task, running)
        });
        let mut uses = Uses {
            name: name.to_string().into(),
            too_many: lines.len() == MOST,
            files: vec![InFile { path: self.path.clone(), found: None, lines }],
            rows: vec![],
            in_clone,
            problem: None,
            going: in_clone,
            scroll: UniformListScrollHandle::new(),
            _search: search,
        };
        uses.arrange();
        self.outline.uses = Some(uses);
        self.outline.over = true;
        cx.notify();
    }

    fn take_uses(&mut self, found: Found, cx: &mut Context<Self>) {
        let Some(uses) = &mut self.outline.uses else { return };
        match found {
            Found::Files(files) => {
                for mut file in files {
                    let left = MOST.saturating_sub(uses.count());
                    uses.too_many |= file.lines.len() > left;
                    file.lines.truncate(left);
                    uses.files.push(file);
                }
                uses.arrange();
            }
            Found::TooMany => uses.too_many = true,
            Found::Problem(problem) => uses.problem = Some(problem),
        }
        cx.notify();
    }

    fn open_use(&mut self, file: usize, line: usize, background: bool, cx: &mut Context<Self>) {
        let Some(file) = self.outline.uses.as_ref().and_then(|uses| uses.files.get(file)) else { return };
        match file.found.clone() {
            Some(found) => clone_search::open(self.account, found, line, background, cx),
            None => self.jump_to((line, line), cx),
        }
    }

    pub(super) fn uses_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(uses) = &self.outline.uses else { return div().into_any_element() };
        let p = cx.palette();
        let back = icon_button("back-to-symbols", Octicon::ArrowLeft, "Back to the symbols", p).on_click(cx.listener(
            |this, _, _, cx| {
                this.outline.uses = None;
                cx.notify();
            },
        ));
        let name = div().min_w_0().truncate().font_family(cx.look().code_font.clone()).child(uses.name.clone());
        let head = self.panel_head(hstack(4.).child(back).child(name), cx).pl(px(6.));
        let says = match (&uses.problem, uses.in_clone) {
            (Some(problem), _) => problem.clone(),
            (None, true) => {
                ui::mac!("Found by name, not by meaning, in this file and in the clone on this Mac.").into()
            }
            (None, false) => {
                ui::mac!("Found by name, not by meaning, in this file only: there is no clone on this Mac.").into()
            }
        };
        let tint = if uses.problem.is_some() { p.fg_danger } else { p.fg_muted };
        let more = match (uses.too_many, uses.going) {
            (true, _) => Some(format!("Only the first {} places show.", grouped(MOST as u64))),
            (false, true) => Some("Searching…".into()),
            _ => None,
        };
        let (account, repo, query) = (self.account, self.repo.clone(), uses.name.to_string());
        let search = Button::new("search-name").small().label("Search the repository").on_click(move |e, _, cx| {
            let route = Route::CodeSearch { repo: Some(repo.clone()), query: query.clone() };
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, e.modifiers().secondary(cx), cx));
        });
        let draw = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            range.map(|row| this.use_row(row, cx)).collect::<Vec<_>>()
        });
        let rows = uniform_list("use-rows", uses.rows.len(), draw).track_scroll(&uses.scroll).size_full();
        vstack(0.)
            .size_full()
            .child(head)
            .child(
                vstack(4.)
                    .flex_none()
                    .px(px(12.))
                    .pb(px(8.))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(div().text_color(color(tint)).child(says))
                    .children(more),
            )
            .child(div().flex_1().min_h_0().relative().child(rows).child(Scrollbar::vertical(&uses.scroll)))
            .child(div().flex_none().p(px(12.)).border_t_1().border_color(color(p.border_muted)).flex().child(search))
            .into_any_element()
    }

    fn use_row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(uses) = &self.outline.uses else { return div().into_any_element() };
        let p = cx.palette();
        let base = hstack(8.).w_full().h(row_height(28., 24., cx)).px(px(12.)).text_size(px(12.));
        let section = |name: &str, n: usize| {
            let count = div().text_color(color(p.fg_muted)).child(grouped(n as u64));
            div().font_weight(FontWeight::SEMIBOLD).flex().gap(px(6.)).child(name.to_string()).child(count)
        };
        match uses.rows.get(row) {
            None => div().into_any_element(),
            Some(Row::Definitions(n)) => base.child(section("Definitions", *n)).into_any_element(),
            Some(Row::Uses(n)) => base.child(section("Uses", *n)).into_any_element(),
            Some(Row::File(file)) => {
                let file = &uses.files[*file];
                let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
                let name = if file.found.is_none() { "In this file" } else { name };
                let folder = if file.found.is_none() { "" } else { folder };
                base.text_color(color(p.fg_muted))
                    .child(octicon(Octicon::FileCode, p.fg_muted).size(px(14.)))
                    .child(div().flex_none().max_w(px(150.)).truncate().child(name.to_string()))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(11.)).child(folder.to_string()))
                    .into_any_element()
            }
            Some(&Row::Line(file, at)) => {
                let place = &uses.files[file].lines[at];
                let line = place.line;
                let back = Some(color(p.bg_attention_muted));
                let mark = HighlightStyle { background_color: back, ..Default::default() };
                let marks: Vec<_> = place.hits.iter().map(|hit| (hit.clone(), mark)).collect();
                let look = cx.look();
                let number = div().flex_none().w(px(36.)).text_right().text_color(color(p.fg_muted));
                let text = StyledText::new(place.text.clone()).with_highlights(marks);
                base.id(("use", row))
                    .role(Role::Link)
                    .aria_label(format!("Line {line}: {}", place.text))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        this.open_use(file, line, e.modifiers().secondary(cx), cx);
                    }))
                    .child(number.child(line.to_string()))
                    .children(place.kind.map(|kind| kind_word(kind, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(look.code_font.clone())
                            .text_size(px(11.))
                            .child(text),
                    )
                    .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};
    use crate::CloneInfo;

    #[test]
    fn names_are_whole_words_outside_of_comments() {
        let text = "let größe = f(x1, 0x1f, self); // größe";
        let found = |skip: &[Range<usize>]| names_in(text, skip).into_iter().map(|at| &text[at]).collect::<Vec<_>>();
        let comment = text.find("//").unwrap()..text.len();
        assert_eq!(found(&[0..3, comment]), ["größe", "f", "x1"]);
        assert_eq!(hits("run(rerun, run_all, run)", "run"), [0..3, 20..23]);
    }

    #[test]
    fn a_long_line_is_cut_around_the_name() {
        let (text, at) = shorten("    a.run();", std::slice::from_ref(&(6..9)));
        assert_eq!((&*text, at.len(), &text[at[0].clone()]), ("a.run();", 1, "run"));
        let long = format!("{}run{}", "ä".repeat(3_000), " b".repeat(3_000));
        let (text, at) = shorten(&long, std::slice::from_ref(&(6_000..6_003)));
        assert!(text.len() <= CUT);
        assert_eq!(&text[at[0].clone()], "run");
    }

    #[gpui_kit::test]
    fn definitions_come_from_the_page_and_from_the_clone(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let path = dir.path().join("rocket");
        std::fs::create_dir_all(path.join("src")).unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&path).status().unwrap().success());
        std::fs::write(path.join("src/a.rs"), "launch();\nlaunch();\n").unwrap();
        std::fs::write(path.join("src/b.rs"), "// launch\n\npub fn launch() {}\nfn launches() {}\n").unwrap();
        std::fs::write(path.join("notes.md"), "# launch\n").unwrap();
        cx.update(|cx| {
            let key = sync::code::blob_raw("acme/rocket", "main", "src/a.rs").key();
            hub(cx).read(cx).store.save_page(1, &key, "fn main() {\n    launch();\n}\n", None, None).unwrap();
            let (name, github) = ("rocket".into(), Some("acme/rocket".into()));
            let clone = CloneInfo { path, name, github, branch: None, ahead: 0, behind: 0, changes: 0 };
            hub(cx).clone().update(cx, |hub, cx| hub.put_clone(clone, cx));
        });
        let window = cx.add_window(|window, cx| {
            let (repo, rev, path) = ("acme/rocket".into(), "main".into(), "src/a.rs".into());
            FileView::new(1, repo, rev, path, None, None, Rc::new(|_, _, _| {}), window, cx)
        });
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.outline.symbols.len(), 1);
                view.find_uses("launch", cx);
            })
            .unwrap();
        // Git answers from its own process, which the test's clock doesn't know about.
        for _ in 0..200 {
            cx.run_until_parked();
            if !window.update(cx, |view, _, _| view.outline.uses.as_ref().unwrap().going).unwrap() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        window
            .update(cx, |view, _, cx| {
                let uses = view.outline.uses.as_ref().unwrap();
                let rows = [
                    Row::Definitions(1),
                    Row::File(1),
                    Row::Line(1, 1),
                    Row::Uses(2),
                    Row::File(0),
                    Row::Line(0, 0),
                    Row::File(1),
                    Row::Line(1, 0),
                ];
                assert_eq!(uses.rows, rows);
                // The page's own text counts for the file on screen, not the clone's.
                assert_eq!((uses.files[0].lines[0].line, uses.files[1].lines[1].line), (2, 3));
                view.open_use(0, 2, false, cx);
                assert_eq!(view.selection, Some((2, 2)));
                assert!(view.close_find(cx) && view.outline.uses.is_none());
            })
            .unwrap();
    }
}
