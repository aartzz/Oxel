//! Sidebar (and narrow-window row) of all search kinds with their counts.

use gpui_kit::{prelude::*, *};
use sync::find::Kind;
use ui::{ActiveLook, Octicon, color, octicon};

use crate::{
    Route,
    bits::{counter, hstack, leads_to, vstack},
    code::format_count,
};

/// Result counts for each search kind. Commits and code stay `None` until opened.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Counts {
    pub code: Option<u64>,
    pub repositories: Option<u64>,
    pub issues: Option<u64>,
    pub pulls: Option<u64>,
    pub discussions: Option<u64>,
    pub people: Option<u64>,
    pub commits: Option<u64>,
    pub topics: Option<u64>,
}

impl Counts {
    fn get(&self, entry: Entry) -> Option<u64> {
        match entry {
            Entry::Code => self.code,
            Entry::Kind(Kind::Repositories) => self.repositories,
            Entry::Issues => self.issues,
            Entry::Pulls => self.pulls,
            Entry::Kind(Kind::Discussions) => self.discussions,
            Entry::Kind(Kind::People) => self.people,
            Entry::Kind(Kind::Commits) => self.commits,
            Entry::Kind(Kind::Topics) => self.topics,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Code,
    Issues,
    Pulls,
    Kind(Kind),
}

/// github.com's order in the search sidebar.
const ENTRIES: &[(Entry, &str, Octicon, &str)] = &[
    (Entry::Code, "Code", Octicon::Code, "find-kind-code"),
    (Entry::Kind(Kind::Repositories), "Repositories", Octicon::Repo, "find-kind-repositories"),
    (Entry::Issues, "Issues", Octicon::IssueOpened, "find-kind-issues"),
    (Entry::Pulls, "Pull requests", Octicon::GitPullRequest, "find-kind-pulls"),
    (Entry::Kind(Kind::Discussions), "Discussions", Octicon::CommentDiscussion, "find-kind-discussions"),
    (Entry::Kind(Kind::People), "Users", Octicon::People, "find-kind-users"),
    (Entry::Kind(Kind::Commits), "Commits", Octicon::GitCommit, "find-kind-commits"),
    (Entry::Kind(Kind::Topics), "Topics", Octicon::Tag, "find-kind-topics"),
];

pub(super) fn render(
    account: u64,
    active: Kind,
    clean_query: &str,
    counts: &Counts,
    narrow: bool,
    on_kind: impl Fn(Kind, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let p = cx.palette();
    let items = ENTRIES.iter().map(|&(entry, label, icon, id)| {
        let selected = entry == Entry::Kind(active);
        let count = counts.get(entry);
        let aria = match count {
            Some(n) => format!("{label} ({})", format_count(n)),
            None => label.to_string(),
        };
        let row = hstack(8.)
            .id(id)
            .aria_label(aria)
            .aria_selected(selected)
            .h(px(32.))
            .px(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(!narrow, |d| d.w_full())
            .when(selected, |d| {
                d.bg(color(p.control_transparent_bg_selected))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_default))
            })
            .when(!selected, |d| d.text_color(color(p.fg_muted)).hover(|s| s.bg(color(p.control_transparent_bg_hover))))
            .child(octicon(icon, if selected { p.fg_default } else { p.fg_muted }))
            .child(div().flex_none().text_size(px(13.)).child(label))
            .when(!narrow, |d| d.child(div().flex_1()))
            .children(count.map(|n| counter(format_count(n), p)));

        match entry {
            Entry::Kind(kind) => {
                let on_kind = on_kind.clone();
                row.role(Role::Button).on_click(move |_, window, cx| on_kind(kind, window, cx)).into_any_element()
            }
            Entry::Code => {
                let route = Route::CodeSearch { repo: None, query: clean_query.to_string() };
                leads_to(row, account, route).into_any_element()
            }
            Entry::Issues => {
                let route = Route::Issues(clean_query.to_string());
                leads_to(row, account, route).into_any_element()
            }
            Entry::Pulls => {
                let route = Route::Pulls(clean_query.to_string());
                leads_to(row, account, route).into_any_element()
            }
        }
    });

    if narrow {
        div().w_full().flex().flex_wrap().gap(px(4.)).children(items).into_any_element()
    } else {
        vstack(2.)
            .w(px(232.))
            .flex_none()
            .child(
                div()
                    .px(px(10.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_muted))
                    .child("Filter by"),
            )
            .children(items)
            .into_any_element()
    }
}
