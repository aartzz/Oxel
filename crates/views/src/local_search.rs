//! Shared local matches for Cmd-K and issue lists.
use crate::{
    Route,
    bits::{hstack, vstack},
    hub, terms,
};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, color, octicon};

pub struct Match {
    pub route: Route,
    pub excerpt: String,
    pub detail: String,
    pub marks: Vec<std::ops::Range<usize>>,
}

fn result(hit: store::LocalHit) -> Option<Match> {
    let repo = hit.repo;
    let detail = match hit.number {
        Some(n) => format!("{repo} #{n}"),
        None => format!("{repo} · {}", hit.kind),
    };
    let route = match hit.kind.as_str() {
        "issue" => Route::Issue { repo, number: hit.number? },
        "pr" => Route::pull(&repo, hit.number?),
        "discussion" => Route::Discussion { repo, number: hit.number? },
        "readme" => Route::Repo(repo),
        "commit" if !hit.title.is_empty() => Route::Commit { repo, sha: hit.title },
        "release" => Route::Releases(repo),
        _ => return None,
    };
    let mut excerpt = String::new();
    let mut marks = vec![];
    let mut start = None;
    for c in hit.excerpt.chars().take(512) {
        match c {
            '\x02' => start = Some(excerpt.len()),
            '\x03' => {
                if let Some(i) = start.take() {
                    marks.push(i..excerpt.len())
                }
            }
            c if c.is_whitespace() => excerpt.push(' '),
            c => excerpt.push(c),
        }
    }
    Some(Match { route, detail, excerpt, marks })
}

pub fn lookup(account: u64, query: String, cx: &App) -> Task<Vec<Match>> {
    let store = hub(cx).read(cx).store.clone();
    cx.background_spawn(async move {
        let mut found = Vec::new();
        for hit in store.search_local(account, &query).unwrap_or_default() {
            if let Some(row) = result(hit)
                && !found.iter().any(|r: &Match| r.route == row.route)
            {
                found.push(row);
            }
        }
        found
    })
}

#[derive(Default)]
pub(crate) struct Matches {
    rows: Vec<Match>,
    pending: Option<Task<()>>,
}

impl Matches {
    pub fn load<T: 'static>(
        &mut self,
        account: u64,
        query: &str,
        pulls: bool,
        repo: Option<&str>,
        get: fn(&mut T) -> &mut Matches,
        cx: &mut Context<T>,
    ) {
        *self = Self::default();
        if !terms::has_words(query) {
            return;
        }
        let mut words = terms::terms(query)
            .filter(|w| !w.contains(':') || w.starts_with("author:") || w.starts_with("repo:"))
            .collect::<Vec<_>>()
            .join(" ");
        words.push_str(if pulls { " is:pr" } else { " is:issue" });
        if let Some(repo) = repo {
            words.push_str(&format!(" repo:{repo}"))
        }
        let task = lookup(account, words, cx);
        self.pending = Some(cx.spawn(async move |this, cx| {
            let rows = task.await;
            let _ = this.update(cx, |this, cx| {
                get(this).rows = rows;
                cx.notify();
            });
        }));
    }

    pub fn panel(&self, account: u64, cx: &App) -> Option<Div> {
        if self.rows.is_empty() {
            return None;
        }
        let p = cx.palette();
        let style = HighlightStyle {
            color: Some(color(p.fg_accent)),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        Some(
            vstack(4.)
                .text_size(px(13.))
                .text_color(color(p.fg_muted))
                .child(ui::mac!("On this Mac · text matches"))
                .children(self.rows.iter().take(3).enumerate().map(|(i, row)| {
                    let route = row.route.clone();
                    let text = StyledText::new(row.excerpt.clone())
                        .with_highlights(row.marks.iter().cloned().map(|r| (r, style)));
                    hstack(8.)
                        .id(("local-match", i))
                        .role(Role::Link)
                        .aria_label(format!("{} · {}", row.detail, row.excerpt))
                        .min_h(px(24.))
                        .cursor_pointer()
                        .rounded(px(4.))
                        .px(px(6.))
                        .py(px(3.))
                        .hover(move |d| d.bg(color(p.bg_muted)))
                        .child(octicon(route.icon(), p.fg_muted))
                        .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_default)).child(text))
                        .child(row.detail.clone())
                        .on_click(move |_, _, cx| {
                            hub(cx).clone().update(cx, |h, cx| h.open(account, route.clone(), false, cx))
                        })
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn marks_are_utf8_byte_ranges() {
        let hit = store::LocalHit {
            key: "k".into(),
            repo: "acme/rocket".into(),
            kind: "pr".into(),
            number: Some(2),
            title: String::new(),
            author: None,
            excerpt: "🚀 \x02café\x03\nnext".into(),
        };
        let row = result(hit).unwrap();
        assert_eq!(row.excerpt, "🚀 café next");
        assert_eq!(&row.excerpt[row.marks[0].clone()], "café");
        assert_eq!(row.route, Route::pull("acme/rocket", 2));
    }
}
