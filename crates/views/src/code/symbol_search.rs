//! Symbols for the command palette: those of the file on screen, and those of its repository from the clone on this Mac.

use std::{sync::Arc, time::Duration};

use git::Search;
use gpui_kit::*;
use ui::{Palette, Symbol, SymbolKind};

use super::{
    clone_search::{self, News, Place},
    code_query::CodeQuery,
    outline, uses,
};
use crate::{Route, hub};

/// So many symbols of a repository are listed.
const MOST: usize = 50;
/// So many files with the typed word are parsed at most.
const PARSED: usize = 150;
/// Shorter words are in nearly every file.
const SHORTEST: usize = 2;
/// Waits for the next letter.
const PAUSE: Duration = Duration::from_millis(120);

/// A symbol, and the page that shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub path: String,
    /// Counted from 1.
    pub line: usize,
    pub route: Route,
}

impl NamedSymbol {
    fn new(symbol: Symbol, repo: &str, rev: &str, path: &str) -> Self {
        let line = symbol.line + 1;
        let (repo, rev, path) = (repo.to_string(), rev.to_string(), path.to_string());
        let route = Route::Lines { repo, rev, path: path.clone(), from: line, to: line };
        Self { name: symbol.name, kind: symbol.kind, path, line, route }
    }

    pub fn tint(&self, p: &Palette) -> u32 {
        outline::tint(self.kind, p)
    }
}

/// How well a name fits what is typed: the lowest is the best. `None` if it doesn't.
fn fit(name: &str, typed: &str) -> Option<u8> {
    let (name, typed) = (name.to_lowercase(), typed.to_lowercase());
    if !typed.split_whitespace().all(|word| name.contains(word)) {
        return None;
    }
    Some(match name.strip_prefix(typed.trim()) {
        Some("") => 0,
        Some(_) => 1,
        None => 2,
    })
}

/// The symbols that fit, the best first, otherwise in the order they came.
pub fn best_symbols(symbols: &[NamedSymbol], typed: &str) -> Vec<NamedSymbol> {
    let mut fitting: Vec<_> = symbols.iter().filter_map(|s| Some((fit(&s.name, typed)?, s))).collect();
    fitting.sort_by_key(|(fit, _)| *fit);
    fitting.into_iter().map(|(_, s)| s.clone()).collect()
}

/// The branch, tag or commit a page is at. Empty for the default branch, and on pages without code.
fn rev_of(route: &Route) -> &str {
    match route {
        Route::Code { rev, .. } | Route::Lines { rev, .. } | Route::Blame { rev, .. } => rev,
        _ => "",
    }
}

/// The symbols of the file that a page shows, as far as its text is in the cache. `None` for pages without a file.
pub fn symbols_in_file(account: u64, route: &Route, cx: &App) -> Option<Task<Vec<NamedSymbol>>> {
    let (Route::Code { repo, rev, path } | Route::Lines { repo, rev, path, .. } | Route::Blame { repo, rev, path }) =
        route
    else {
        return None;
    };
    let language = ui::language(path).filter(|language| ui::has_symbols(language))?;
    let hub = hub(cx).read(cx);
    // The page asks for the default branch by its name once it knows it.
    let default = hub.repo_head(account, repo).and_then(|head| head.default_branch).map(|branch| branch.name);
    let revs = if rev.is_empty() { [default, Some("HEAD".into())] } else { [Some(rev.clone()), None] };
    let store = hub.store.clone();
    let (repo, rev, path) = (repo.clone(), rev.clone(), path.clone());
    Some(cx.background_spawn(async move {
        let mut texts = revs.into_iter().flatten().filter_map(|rev| {
            let key = sync::code::blob_raw(&repo, &rev, &path).key();
            store.page(account, &key).ok().flatten().map(|saved| saved.body)
        });
        let symbols = texts.next().map(|text| ui::symbols(language, &text)).unwrap_or_default();
        symbols.into_iter().map(|symbol| NamedSymbol::new(symbol, &repo, &rev, &path)).collect()
    }))
}

/// Symbols of a page's repository with the typed words in their names, from the clone on this Mac. Dropping the task
/// ends the search. `None` if there is no clone, or too little is typed.
pub fn symbols_in_clone(route: &Route, typed: &str, cx: &App) -> Option<Task<Vec<NamedSymbol>>> {
    let (repo, _) = route.section()?;
    let clone = hub(cx).read(cx).clone_of(&repo)?;
    let longest = typed.split_whitespace().max_by_key(|word| word.len())?.to_string();
    if longest.chars().count() < SHORTEST {
        return None;
    }
    let rev = rev_of(route).to_string();
    let place = Place { revs: uses::revs(&rev), ..Place::of(clone) };
    let typed = typed.to_string();
    Some(cx.spawn(async move |cx| {
        cx.background_executor().timer(PAUSE).await;
        let search = Search { text: longest, ..Search::default() };
        let (news, running) = cx.update(|cx| clone_search::start(vec![place], search, CodeQuery::default(), cx));
        let found = cx.background_spawn(async move {
            // Ends git when enough is found, or when nobody waits any more.
            let _running = running;
            let mut found: Vec<NamedSymbol> = vec![];
            let mut parsed = 0;
            while let Ok(News::Files(files)) = news.recv().await {
                for file in files {
                    if parsed == PARSED || found.len() >= MOST {
                        return found;
                    }
                    if !ui::language(&file.path).is_some_and(ui::has_symbols) {
                        continue;
                    }
                    parsed += 1;
                    let file = Arc::new(file);
                    let fitting = uses::symbols_of(&file).into_iter().filter(|s| fit(&s.name, &typed).is_some());
                    found.extend(fitting.filter_map(|symbol| {
                        let line = symbol.line + 1;
                        let named = NamedSymbol::new(symbol, &repo, &rev, &file.path);
                        match file.rev {
                            Some(_) => Some(named),
                            // Files on disk can differ from the page's.
                            None => Some(NamedSymbol { route: clone_search::on_github(&file, line)?, ..named }),
                        }
                    }));
                }
            }
            found
        });
        found.await
    }))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};
    use crate::CloneInfo;

    #[test]
    fn whole_names_come_before_beginnings_and_parts() {
        let symbol = |name: &str| NamedSymbol {
            name: name.into(),
            kind: SymbolKind::Function,
            path: "a.rs".into(),
            line: 1,
            route: Route::Home,
        };
        let all = ["prelaunch", "launch_pad", "Launch", "land"].map(symbol);
        let names = |typed| best_symbols(&all, typed).into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names("launch"), ["Launch", "launch_pad", "prelaunch"]);
        assert_eq!(names("pad la"), ["launch_pad"]);
        assert_eq!(names("").len(), 4);
    }

    #[gpui_kit::test]
    async fn symbols_come_from_the_file_and_the_clone(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let path = dir.path().join("rocket");
        std::fs::create_dir_all(&path).unwrap();
        let git = |args: &[&str]| {
            let set = ["-c", "user.name=T", "-c", "user.email=t@oxel.dev", "-c", "commit.gpgsign=false"];
            let done = std::process::Command::new("git").args(set).args(args).current_dir(&path).status().unwrap();
            assert!(done.success(), "{args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(path.join("b.rs"), "// launch\nfn launch() {}\nfn land() {}\nfn relaunch() {}\n").unwrap();
        std::fs::write(path.join("c.txt"), "launch\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "One"]);
        let route = Route::Code { repo: "acme/rocket".into(), rev: "main".into(), path: "a.rs".into() };
        cx.update(|cx| {
            let key = sync::code::blob_raw("acme/rocket", "main", "a.rs").key();
            hub(cx).read(cx).store.save_page(1, &key, "\nfn main() {}\n", None, None).unwrap();
            let (name, github) = ("rocket".into(), Some("acme/rocket".into()));
            let clone = CloneInfo { path: path.clone(), name, github, branch: None, ahead: 0, behind: 0, changes: 0 };
            hub(cx).clone().update(cx, |hub, cx| hub.put_clone(clone, cx));
        });
        let here = cx.update(|cx| symbols_in_file(1, &route, cx)).unwrap().await;
        assert_eq!(here.iter().map(|s| (&*s.name, s.line)).collect::<Vec<_>>(), [("main", 2)]);

        assert!(cx.update(|cx| symbols_in_clone(&route, "l", cx)).is_none());
        let there = cx.update(|cx| symbols_in_clone(&route, "launch", cx)).unwrap();
        cx.executor().advance_clock(PAUSE);
        let there = there.await;
        assert_eq!(there.iter().map(|s| (&*s.name, s.line)).collect::<Vec<_>>(), [("launch", 2), ("relaunch", 4)]);
        let (repo, rev, path) = ("acme/rocket".into(), "main".into(), "b.rs".into());
        assert_eq!(there[0].route, Route::Lines { repo, rev, path, from: 2, to: 2 });
        assert!(cx.update(|cx| symbols_in_file(1, &Route::Home, cx)).is_none());
    }
}
