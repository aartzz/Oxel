use super::*;
use github::{
    code::{GitTree, GqlBranchesData},
    models::Repository,
};
use sync::{Priority, code};

#[derive(Default)]
pub(super) struct List {
    pub key: String,
    pub rows: Vec<Entry>,
    loading: bool,
    pub changed: bool,
}

impl Palette {
    pub(super) fn repository(&self) -> Option<String> {
        self.level.clone().or_else(|| self.here.as_ref()?.route.section().map(|s| s.0))
    }

    fn code(&self) -> Option<(&str, &str, &str)> {
        match &self.here.as_ref()?.route {
            Route::Code { repo, rev, path }
            | Route::Lines { repo, rev, path, .. }
            | Route::Blame { repo, rev, path } => Some((repo, rev, path)),
            _ => None,
        }
    }

    fn default_branch(&self, repo: &str, cx: &App) -> String {
        hub(cx)
            .read(cx)
            .saved::<Repository>(self.account, &code::repository(repo))
            .map(|r| r.default_branch.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "HEAD".into())
    }

    fn file(&self, cx: &App) -> Option<(String, String, String)> {
        let (repo, rev, path) = self.code()?;
        if path.is_empty() {
            return None;
        }
        // A Code route can also be a folder.
        let base = if rev.is_empty() { self.default_branch(repo, cx) } else { rev.into() };
        let h = hub(cx).read(cx);
        if let Some(tree) = h.saved::<GitTree>(self.account, &code::tree(repo, &base, true))
            && tree.tree.iter().any(|e| e.path == path && e.kind != "blob")
        {
            return None;
        }
        Some((repo.into(), rev.into(), path.into()))
    }

    pub(super) fn line(&mut self, text: &str, cx: &App) -> Vec<Row> {
        self.empty = "Open a file to go to a line.";
        let Some((repo, rev, path)) = self.file(cx) else { return vec![] };
        self.empty = "Type a line or range, like :120 or :10-20.";
        let (a, b) = text.split_once('-').unwrap_or((text, text));
        let (Ok(from), Ok(to)) = (a.parse::<usize>(), b.parse::<usize>()) else { return vec![] };
        if from == 0 || to < from {
            return vec![];
        }
        let route = Route::Lines { repo, rev, path: path.clone(), from, to };
        let label = if from == to { format!("Line {from}") } else { format!("Lines {from}–{to}") };
        vec![Entry::go(label, route, cx.palette()).detail(path).row(&Query::new(&text.replace('-', " ")))]
    }

    pub(super) fn load(&mut self, repo: &str, files: bool, cx: &App) {
        let h = hub(cx).read(cx);
        let account = self.account;
        let default = self.default_branch(repo, cx);
        let rev = if self.level.is_none() { self.code().map_or("", |c| c.1) } else { "" }.to_string();
        let base = if rev.is_empty() { &default } else { &rev };
        let want = if files { code::tree(repo, base, true) } else { code::branches(repo, &default) };
        let list = if files { &mut self.files } else { &mut self.branches };
        let key = want.key();
        if list.key != key || list.changed {
            let p = cx.palette();
            let rows = if files {
                h.saved::<GitTree>(account, &want).map(|tree| {
                    tree.tree
                        .iter()
                        .filter(|e| e.kind == "blob")
                        .map(|e| {
                            let route = Route::Code { repo: repo.into(), rev: rev.clone(), path: e.path.clone() };
                            Entry::go(e.path.clone(), route, p)
                        })
                        .collect()
                })
            } else {
                h.saved::<GqlBranchesData>(account, &want).map(|data| {
                    data.repository
                        .iter()
                        .flat_map(|r| &r.refs.nodes)
                        .map(|b| {
                            let route = Route::Code { repo: repo.into(), rev: b.name.clone(), path: String::new() };
                            Entry::new(b.name.clone(), Octicon::GitBranch, p.fg_muted, Pick::Go(route))
                        })
                        .collect()
                })
            };
            let loading = rows.is_none() && list.key != key;
            if loading {
                h.engine.want(account, want, Priority::Now, 60);
            }
            *list = List { key, loading, changed: false, rows: rows.unwrap_or_default() };
        }
        if list.loading {
            self.empty = "Loading…";
        }
    }
}
