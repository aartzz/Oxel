//! How a list is laid out: in which groups, and with which columns. Both are remembered for each list.
//!
//! A list in groups holds its rows in the order of the groups, so keys, ranges and the peek go on counting
//! rows. A row with two labels or two assignees is in both groups, and is still one thread when it's changed.

use std::collections::BTreeMap;

use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use ui::{Octicon, Palette, color, time};

use crate::bits::{grouped, hstack};

/// The heights of what a list has besides its rows.
pub(crate) const HEAD: f32 = 37.;
pub(crate) const FOOT: f32 = 48.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum By {
    Repository,
    Milestone,
    Assignee,
    Label,
    Review,
}

impl By {
    fn name(self) -> &'static str {
        match self {
            Self::Repository => "Repository",
            Self::Milestone => "Milestone",
            Self::Assignee => "Assignee",
            Self::Label => "Label",
            Self::Review => "Review state",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Column {
    Labels,
    Comments,
    Assignees,
    Checks,
    Lines,
    Changed,
}

impl Column {
    const ALL: [Self; 6] = [Self::Labels, Self::Comments, Self::Assignees, Self::Checks, Self::Lines, Self::Changed];

    fn name(self) -> &'static str {
        match self {
            Self::Labels => "Labels",
            Self::Comments => "Comments",
            Self::Assignees => "Assignees",
            Self::Checks => "Checks",
            Self::Lines => "Changed lines",
            Self::Changed => "Last change",
        }
    }

    fn only_pulls(self) -> bool {
        matches!(self, Self::Checks | Self::Lines)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Shape {
    pub by: Option<By>,
    columns: Vec<Column>,
}

impl Shape {
    /// What a list had before anyone chose. `repo` is `None` for the lists across repositories.
    fn usual(repo: Option<&str>) -> Self {
        let mut columns = vec![Column::Labels, Column::Comments, Column::Assignees];
        columns.extend(repo.map(|_| Column::Checks));
        Self { by: None, columns }
    }

    fn key(account: u64, repo: Option<&str>, kind: &str) -> String {
        format!("lists.shape:{account}:{}:{kind}", repo.unwrap_or("*").to_ascii_lowercase())
    }

    pub fn saved(store: &store::Store, account: u64, repo: Option<&str>, kind: &str) -> Self {
        store.setting(&Self::key(account, repo, kind)).ok().flatten().unwrap_or_else(|| Self::usual(repo))
    }

    pub fn save(&self, store: &store::Store, account: u64, repo: Option<&str>, kind: &str) {
        let _ = store.set_setting(&Self::key(account, repo, kind), self);
    }

    pub fn has(&self, column: Column) -> bool {
        self.columns.contains(&column)
    }

    fn with(&self, column: Column) -> Self {
        let mut new = self.clone();
        if self.has(column) {
            new.columns.retain(|c| *c != column);
        } else {
            new.columns.push(column);
        }
        new
    }
}

/// What the groups are made from.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// Only in lists across repositories, where two may have a milestone with the same name.
    pub repo: Option<String>,
    /// When it's due, and its title.
    pub milestone: Option<(Option<String>, String)>,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    /// `None` while GitHub hasn't said.
    pub review: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Head {
    pub name: String,
    pub count: usize,
}

/// The first row of each group.
pub(crate) type Heads = BTreeMap<usize, Head>;

/// Groups in their order: what comes first, then by what, then the name.
type Place = (u8, String, String);

fn places(by: By, facts: Facts) -> Vec<Place> {
    let last = |name: &str| vec![(9, String::new(), name.to_string())];
    let all = |names: Vec<String>, none: &str| {
        if names.is_empty() {
            return last(none);
        }
        names.into_iter().map(|name| (0, name.to_lowercase(), name)).collect()
    };
    match by {
        By::Repository => all(facts.repo.into_iter().collect(), "Unknown repository"),
        By::Assignee => all(facts.assignees, "Nobody assigned"),
        By::Label => all(facts.labels, "No label"),
        By::Milestone => match facts.milestone {
            None => last("No milestone"),
            Some((due, title)) => {
                let name = facts.repo.map_or_else(|| title.clone(), |repo| format!("{title} · {repo}"));
                vec![(u8::from(due.is_none()), due.unwrap_or_else(|| name.to_lowercase()), name)]
            }
        },
        By::Review => {
            let (at, name) = match facts.review.as_ref().map(Option::as_deref) {
                Some(Some("REVIEW_REQUIRED")) => (0, "Review required"),
                Some(Some("CHANGES_REQUESTED")) => (1, "Changes requested"),
                Some(Some("APPROVED")) => (2, "Approved"),
                Some(_) => (3, "No review required"),
                None => (4, "Not known yet"),
            };
            vec![(at, String::new(), name.into())]
        }
    }
}

/// Puts rows into groups. Inside a group they keep their order.
pub(crate) fn arrange<T: Clone>(items: Vec<T>, by: Option<By>, facts: impl Fn(&T) -> Facts) -> (Vec<T>, Heads) {
    let Some(by) = by else { return (items, Heads::new()) };
    let mut groups: BTreeMap<(u8, String), (String, Vec<T>)> = BTreeMap::new();
    for item in items {
        for (rank, order, name) in places(by, facts(&item)) {
            // Two milestones may be due on the same day.
            let order = if by == By::Milestone { format!("{order}\n{name}") } else { order };
            groups.entry((rank, order)).or_insert_with(|| (name, vec![])).1.push(item.clone());
        }
    }
    let (mut rows, mut heads) = (vec![], Heads::new());
    for (name, group) in groups.into_values() {
        heads.insert(rows.len(), Head { name, count: group.len() });
        rows.extend(group);
    }
    (rows, heads)
}

/// A row by its thread and its group, to find it again after the list changed.
pub(crate) type Spot = (u64, Option<String>);

pub(crate) fn spot(heads: &Heads, at: usize, id: u64) -> Spot {
    (id, heads.range(..=at).next_back().map(|(_, head)| head.name.clone()))
}

/// Where that row is now. If it left its group, wherever its thread is.
pub(crate) fn find(heads: &Heads, spot: &Spot, ids: impl Iterator<Item = u64>) -> Option<usize> {
    let at: Vec<usize> = ids.enumerate().filter(|(_, id)| *id == spot.0).map(|(at, _)| at).collect();
    at.iter().copied().find(|&i| self::spot(heads, i, spot.0) == *spot).or(at.first().copied())
}

/// Where to scroll so that what someone reads stays, though rows came in above it. `None` at the very top,
/// where new rows are welcome. The line above a group is part of its first row.
pub(crate) fn stay(top: ListOffset, old: &Heads, new: &Heads, at: Option<usize>) -> Option<ListOffset> {
    let item_ix = at.filter(|_| top.item_ix > 0)?;
    let height = |heads: &Heads, at: usize| if heads.contains_key(&at) { px(HEAD) } else { px(0.) };
    let offset = top.offset_in_item + height(new, item_ix) - height(old, top.item_ix);
    Some(ListOffset { item_ix, offset_in_item: offset.max(px(0.)) })
}

/// The line above a group. While more pages may come, its number isn't the last word.
pub(crate) fn head_line(head: &Head, more: bool, p: &Palette) -> Div {
    let count = if more { format!("{} so far", head.count) } else { head.count.to_string() };
    hstack(8.)
        .h(px(HEAD))
        .px(px(16.))
        .bg(color(p.bg_muted))
        .border_b_1()
        .border_color(color(p.border_muted))
        .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(head.name.clone()))
        .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(count))
}

/// Added and removed lines, in a column.
pub(crate) fn lines(change: Option<(u64, u64)>, p: &Palette) -> Div {
    let cell = hstack(4.).w(px(92.)).flex_none().justify_end().text_size(px(12.));
    let Some((added, removed)) = change else { return cell };
    cell.child(div().text_color(color(p.fg_success)).child(format!("+{}", grouped(added))))
        .child(div().text_color(color(p.fg_danger)).child(format!("−{}", grouped(removed))))
}

/// When something last happened, in a column.
pub(crate) fn changed(at: &str, now: i64, p: &Palette) -> Div {
    let cell =
        hstack(4.).w(px(time::column(56.))).flex_none().justify_end().text_size(px(12.)).text_color(color(p.fg_muted));
    if at.is_empty() { cell } else { cell.child(time::short_ago(at, now)) }
}

/// Groups and columns in one menu.
pub(crate) fn menu(
    shape: &Shape,
    pulls: bool,
    everywhere: bool,
    choose: impl Fn(Shape, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    use ui::{Button, ButtonVariants, DropdownMenu, PopupMenuItem};
    let shape = shape.clone();
    let name =
        shape.by.map_or("Groups and columns".to_string(), |by| format!("Grouped by {}", by.name().to_lowercase()));
    Button::new("shape")
        .ghost()
        .icon(Octicon::Table)
        .tooltip(name.clone())
        .accessibility_label(name)
        .dropdown_menu(move |mut menu, _, _| {
            let item = |label: &'static str, on: bool, new: Shape| {
                let choose = choose.clone();
                PopupMenuItem::new(label).checked(on).on_click(move |_, window, cx| choose(new.clone(), window, cx))
            };
            menu =
                menu.label("Group by").item(item("Nothing", shape.by.is_none(), Shape { by: None, ..shape.clone() }));
            for by in [By::Repository, By::Milestone, By::Assignee, By::Label, By::Review] {
                if (by == By::Repository && !everywhere) || (by == By::Review && !pulls) {
                    continue;
                }
                menu = menu.item(item(by.name(), shape.by == Some(by), Shape { by: Some(by), ..shape.clone() }));
            }
            menu = menu.separator().label("Columns");
            for column in Column::ALL.into_iter().filter(|c| pulls || !c.only_pulls()) {
                menu = menu.item(item(column.name(), shape.has(column), shape.with(column)));
            }
            menu
        })
        .into_any_element()
}

/// The end of a list in groups. It doesn't load by itself: rows would come in above whoever reads the end.
pub(crate) fn foot(
    here: u64,
    all: Option<u64>,
    state: Foot,
    more: impl Fn(&mut Window, &mut App) + 'static,
    p: &Palette,
) -> Div {
    use ui::{Button, Disableable};
    let says = match (&state, all) {
        (Foot::Failed(why), _) => why.clone(),
        (Foot::Full, _) => format!("GitHub only gives the first {}. The groups are made from those.", grouped(here)),
        (_, Some(all)) => format!("The groups are made from the first {} of {}.", grouped(here), grouped(all)),
        (_, None) => format!("The groups are made from the first {}.", grouped(here)),
    };
    let label = match state {
        Foot::Ready => "Load more",
        Foot::Loading => "Loading…",
        Foot::Failed(_) => "Try again",
        Foot::Full => "",
    };
    hstack(12.)
        .h(px(FOOT))
        .px(px(16.))
        .justify_center()
        .border_t_1()
        .border_color(color(p.border_muted))
        .child(div().min_w_0().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(says))
        .when(!matches!(state, Foot::Full), |d| {
            d.child(
                Button::new("load-more-groups")
                    .small()
                    .label(label)
                    .disabled(matches!(state, Foot::Loading))
                    .on_click(move |_, window, cx| more(window, cx)),
            )
        })
}

pub(crate) enum Foot {
    Ready,
    Loading,
    Failed(String),
    /// There is more, but GitHub's search ends here.
    Full,
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn facts(labels: &[&str]) -> Facts {
        Facts { labels: labels.iter().map(|l| l.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn a_row_with_two_labels_is_in_both_groups() {
        let rows = vec![(1, vec!["ui", "Bug"]), (2, vec![]), (3, vec!["bug"])];
        let (rows, heads) = arrange(rows, Some(By::Label), |(_, labels)| facts(labels));
        assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), [1, 3, 1, 2]);
        let said: Vec<_> = heads.iter().map(|(at, h)| (*at, h.name.as_str(), h.count)).collect();
        assert_eq!(said, [(0, "Bug", 2), (2, "ui", 1), (3, "No label", 1)]);
    }

    #[test]
    fn a_row_is_found_again_in_its_group() {
        let heads: Heads = [(0, "a"), (2, "b")].map(|(at, n)| (at, Head { name: n.into(), count: 1 })).into();
        let ids = || [1, 2, 1, 3].into_iter();
        assert_eq!(find(&heads, &spot(&heads, 2, 1), ids()), Some(2));
        assert_eq!(find(&heads, &(1, Some("gone".into())), ids()), Some(0));
        assert_eq!(find(&heads, &(7, Some("a".into())), ids()), None);
    }

    #[test]
    fn what_is_read_stays_though_a_line_comes_or_goes() {
        let heads = |at: &[usize]| -> Heads { at.iter().map(|&i| (i, Head { name: "a".into(), count: 1 })).collect() };
        let top = |item_ix, y| ListOffset { item_ix, offset_in_item: px(y) };
        let moved = stay(top(3, 50.), &heads(&[0, 3]), &heads(&[0]), Some(6)).unwrap();
        assert_eq!((moved.item_ix, moved.offset_in_item), (6, px(50. - HEAD)));
        assert!(stay(top(0, 5.), &heads(&[0]), &heads(&[0]), Some(4)).is_none());
    }

    #[test]
    fn milestones_that_are_due_come_first_and_keep_apart() {
        let due = |day: Option<&str>, title: &str| Some((day.map(String::from), title.to_string()));
        let rows = vec![None, due(None, "later"), due(Some("2026-02"), "b"), due(Some("2026-02"), "a")];
        let (_, heads) = arrange(rows, Some(By::Milestone), |m| Facts { milestone: m.clone(), ..Default::default() });
        assert_eq!(heads.values().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["a", "b", "later", "No milestone"]);
    }
}
