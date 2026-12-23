//! Pure data transformations for a project view: cells, grouping, sorting, and sums.

use std::cmp::Ordering;
use std::collections::HashMap;

use github::{
    graph::Actor,
    projects::{
        Choice, Field, IssueType, Item, Iteration, LinkedPr, ParentIssue, ProjectLabel, ProjectMilestone, Reviewer,
        SubIssuesSummary, Value,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Issue,
    PullRequest,
    Draft,
    Redacted,
}

/// Value of one cell in a project table, used by both sorting and drawing.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Empty,
    Title {
        title: String,
        number: Option<u64>,
        kind: ItemKind,
        state: Option<String>,
        state_reason: Option<String>,
        is_draft: bool,
        repo: Option<String>,
    },
    Text(String),
    Number(f64),
    Date(String),
    Choice(Choice),
    Choices(Vec<Choice>),
    Iteration(Iteration),
    Assignees(Vec<Actor>),
    Labels(Vec<ProjectLabel>),
    Milestone(ProjectMilestone),
    Repository(String),
    LinkedPrs(Vec<LinkedPr>),
    Reviewers(Vec<Reviewer>),
    Parent(ParentIssue),
    SubIssues(SubIssuesSummary),
    IssueType(IssueType),
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
}

/// One group of items (e.g. a table group or a board column).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub key: Option<String>,
    pub name: String,
    pub color: Option<String>,
    /// Indices into the slice of items passed to [`group`].
    pub items: Vec<usize>,
}

/// Extracts the display/sort cell for `field` on `item`.
/// Built-in fields come from `item.content`; custom fields come from `item.field_values`.
pub fn cell(item: &Item, field: &Field) -> Cell {
    match field.data_type.as_str() {
        "TITLE" => title_cell(item),
        "ASSIGNEES" => {
            let Some(c) = &item.content else { return Cell::Empty };
            let list: Vec<Actor> = c.assignees.iter().cloned().collect();
            if list.is_empty() { Cell::Empty } else { Cell::Assignees(list) }
        }
        "LABELS" => {
            let Some(c) = &item.content else { return Cell::Empty };
            let list: Vec<ProjectLabel> = c.labels.iter().cloned().collect();
            if list.is_empty() { Cell::Empty } else { Cell::Labels(list) }
        }
        "MILESTONE" => item.content.as_ref().and_then(|c| c.milestone.clone()).map_or(Cell::Empty, Cell::Milestone),
        "REPOSITORY" => item
            .content
            .as_ref()
            .and_then(|c| c.repository.as_ref())
            .filter(|r| !r.name_with_owner.is_empty())
            .map_or(Cell::Empty, |r| Cell::Repository(r.name_with_owner.clone())),
        "LINKED_PULL_REQUESTS" => {
            let Some(c) = &item.content else { return Cell::Empty };
            let list: Vec<LinkedPr> = c.linked_prs.iter().cloned().collect();
            if list.is_empty() { Cell::Empty } else { Cell::LinkedPrs(list) }
        }
        "REVIEWERS" => {
            let Some(c) = &item.content else { return Cell::Empty };
            let list = c.reviewers();
            if list.is_empty() { Cell::Empty } else { Cell::Reviewers(list) }
        }
        "PARENT_ISSUE" => item.content.as_ref().and_then(|c| c.parent.clone()).map_or(Cell::Empty, Cell::Parent),
        "SUB_ISSUES_PROGRESS" => item
            .content
            .as_ref()
            .and_then(|c| c.sub_issues_summary.clone())
            .filter(|s| s.total > 0)
            .map_or(Cell::Empty, Cell::SubIssues),
        "ISSUE_TYPE" | "TYPE" => {
            item.content.as_ref().and_then(|c| c.issue_type.clone()).map_or(Cell::Empty, Cell::IssueType)
        }
        "CREATED_AT" | "CREATED" => item
            .content
            .as_ref()
            .map(|c| &c.created_at)
            .filter(|s| !s.is_empty())
            .map_or(Cell::Empty, |s| Cell::Date(s.clone())),
        "UPDATED_AT" | "UPDATED" => {
            let ts = item
                .content
                .as_ref()
                .map(|c| c.updated_at.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(item.updated_at.as_str());
            if ts.is_empty() { Cell::Empty } else { Cell::Date(ts.to_string()) }
        }
        "CLOSED_AT" | "CLOSED" => item
            .content
            .as_ref()
            .and_then(|c| c.closed_at.as_deref())
            .filter(|s| !s.is_empty())
            .map_or(Cell::Empty, |s| Cell::Date(s.to_string())),
        _ => match item.value(&field.id) {
            Some(Value::Text(s)) if !s.is_empty() => Cell::Text(s),
            Some(Value::Number(n)) if n.is_finite() => Cell::Number(n),
            Some(Value::Date(d)) if !d.is_empty() => Cell::Date(d),
            Some(Value::Choice { id, name, color }) => Cell::Choice(Choice { id, name, color, description: None }),
            Some(Value::Choices(list)) if !list.is_empty() => Cell::Choices(list),
            Some(Value::Iteration { id, title, start, duration }) => {
                Cell::Iteration(Iteration { id, title, start_date: start, duration })
            }
            _ => builtin_timestamp_fallback(item, field),
        },
    }
}

fn builtin_timestamp_fallback(item: &Item, field: &Field) -> Cell {
    let Some(c) = &item.content else { return Cell::Empty };
    match field.name.to_ascii_lowercase().as_str() {
        "created" if !c.created_at.is_empty() => Cell::Date(c.created_at.clone()),
        "updated" => {
            let ts = if c.updated_at.is_empty() { &item.updated_at } else { &c.updated_at };
            if ts.is_empty() { Cell::Empty } else { Cell::Date(ts.clone()) }
        }
        "closed" => c.closed_at.as_deref().filter(|s| !s.is_empty()).map_or(Cell::Empty, |s| Cell::Date(s.to_string())),
        _ => Cell::Empty,
    }
}

pub fn title_cell(item: &Item) -> Cell {
    if item.kind == "REDACTED" || item.content.is_none() {
        return Cell::Title {
            title: String::new(),
            number: None,
            kind: ItemKind::Redacted,
            state: None,
            state_reason: None,
            is_draft: false,
            repo: None,
        };
    }
    let Some(c) = &item.content else { return Cell::Empty };
    let kind = match item.kind.as_str() {
        "PULL_REQUEST" => ItemKind::PullRequest,
        "DRAFT_ISSUE" => ItemKind::Draft,
        _ => match c.kind.as_str() {
            "PullRequest" => ItemKind::PullRequest,
            "DraftIssue" => ItemKind::Draft,
            _ => ItemKind::Issue,
        },
    };
    Cell::Title {
        title: c.title.clone(),
        number: if kind == ItemKind::Draft { None } else { c.number },
        kind,
        state: c.state.clone(),
        state_reason: c.state_reason.clone(),
        is_draft: c.is_draft,
        repo: c.repository.as_ref().map(|r| r.name_with_owner.clone()).filter(|s| !s.is_empty()),
    }
}

/// Groups `indices` (indices into `items`) by `field`.
/// Empty groups are dropped unless `keep_empty` is true (boards keep them).
pub fn group(items: &[Item], indices: &[usize], field: &Field, keep_empty: bool) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut none_items: Vec<usize> = Vec::new();

    match field.data_type.as_str() {
        "SINGLE_SELECT" => {
            let mut by_id: HashMap<String, usize> = HashMap::new();
            for opt in &field.options {
                by_id.insert(opt.id.clone(), groups.len());
                groups.push(Group {
                    key: Some(opt.id.clone()),
                    name: opt.name.clone(),
                    color: (!opt.color.is_empty()).then(|| opt.color.clone()),
                    items: Vec::new(),
                });
            }
            for &idx in indices {
                match cell(&items[idx], field) {
                    Cell::Choice(c) => {
                        if let Some(&g) = by_id.get(&c.id) {
                            groups[g].items.push(idx);
                        } else {
                            by_id.insert(c.id.clone(), groups.len());
                            groups.push(Group {
                                key: Some(c.id),
                                name: c.name,
                                color: (!c.color.is_empty()).then_some(c.color),
                                items: vec![idx],
                            });
                        }
                    }
                    _ => none_items.push(idx),
                }
            }
        }
        "ITERATION" => {
            let mut completed = field.completed.clone();
            completed.sort_by(|a, b| a.start_date.cmp(&b.start_date).then_with(|| a.title.cmp(&b.title)));
            let mut active = field.iterations.clone();
            active.sort_by(|a, b| a.start_date.cmp(&b.start_date).then_with(|| a.title.cmp(&b.title)));
            let mut by_id: HashMap<String, usize> = HashMap::new();
            for it in completed.into_iter().chain(active) {
                if !by_id.contains_key(&it.id) {
                    by_id.insert(it.id.clone(), groups.len());
                    groups.push(Group { key: Some(it.id), name: it.title, color: None, items: Vec::new() });
                }
            }
            for &idx in indices {
                match cell(&items[idx], field) {
                    Cell::Iteration(it) => {
                        if let Some(&g) = by_id.get(&it.id) {
                            groups[g].items.push(idx);
                        } else {
                            by_id.insert(it.id.clone(), groups.len());
                            groups.push(Group { key: Some(it.id), name: it.title, color: None, items: vec![idx] });
                        }
                    }
                    _ => none_items.push(idx),
                }
            }
        }
        "NUMBER" => {
            let mut entries: Vec<(f64, Vec<usize>)> = Vec::new();
            for &idx in indices {
                match cell(&items[idx], field) {
                    Cell::Number(n) => {
                        if let Some(slot) = entries.iter_mut().find(|(v, _)| v.to_bits() == n.to_bits()) {
                            slot.1.push(idx);
                        } else {
                            entries.push((n, vec![idx]));
                        }
                    }
                    _ => none_items.push(idx),
                }
            }
            entries.sort_by(|(a, _), (b, _)| a.total_cmp(b));
            for (n, list) in entries {
                let label = format_number(n);
                groups.push(Group { key: Some(label.clone()), name: label, color: None, items: list });
            }
        }
        "ASSIGNEES" => {
            let mut map: HashMap<String, (String, Vec<usize>)> = HashMap::new();
            for &idx in indices {
                match cell(&items[idx], field) {
                    Cell::Assignees(people) if !people.is_empty() => {
                        for p in people {
                            let k = p.login.to_ascii_lowercase();
                            map.entry(k).or_insert_with(|| (p.login, Vec::new())).1.push(idx);
                        }
                    }
                    _ => none_items.push(idx),
                }
            }
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (k, (name, list)) in entries {
                groups.push(Group { key: Some(k), name, color: None, items: list });
            }
        }
        "LABELS" => {
            let mut map: HashMap<String, (String, Vec<usize>)> = HashMap::new();
            for &idx in indices {
                match cell(&items[idx], field) {
                    Cell::Labels(labels) if !labels.is_empty() => {
                        for l in labels {
                            let k = l.name.to_ascii_lowercase();
                            map.entry(k).or_insert_with(|| (l.name, Vec::new())).1.push(idx);
                        }
                    }
                    _ => none_items.push(idx),
                }
            }
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (k, (name, list)) in entries {
                groups.push(Group { key: Some(k), name, color: None, items: list });
            }
        }
        "MULTI_SELECT" => {
            let mut by_id: HashMap<String, usize> = HashMap::new();
            for opt in &field.options {
                by_id.insert(opt.id.clone(), groups.len());
                groups.push(Group {
                    key: Some(opt.id.clone()),
                    name: opt.name.clone(),
                    color: (!opt.color.is_empty()).then(|| opt.color.clone()),
                    items: Vec::new(),
                });
            }
            for &idx in indices {
                match cell(&items[idx], field) {
                    Cell::Choices(choices) if !choices.is_empty() => {
                        for c in choices {
                            if let Some(&g) = by_id.get(&c.id) {
                                groups[g].items.push(idx);
                            } else {
                                by_id.insert(c.id.clone(), groups.len());
                                groups.push(Group {
                                    key: Some(c.id),
                                    name: c.name,
                                    color: (!c.color.is_empty()).then_some(c.color),
                                    items: vec![idx],
                                });
                            }
                        }
                    }
                    _ => none_items.push(idx),
                }
            }
        }
        _ => {
            // Text, dates, repository, milestone, parent, issue type, etc.: group by label ascending.
            let mut map: HashMap<String, (String, Option<String>, Vec<usize>)> = HashMap::new();
            for &idx in indices {
                let key_name = match cell(&items[idx], field) {
                    Cell::Text(s) => Some((s.to_lowercase(), s, None)),
                    Cell::Date(d) => Some((d.clone(), d, None)),
                    Cell::Repository(r) => Some((r.to_lowercase(), r, None)),
                    Cell::Milestone(m) => Some((m.title.to_lowercase(), m.title, None)),
                    Cell::Parent(p) => Some((p.title.to_lowercase(), p.title, None)),
                    Cell::IssueType(t) => Some((t.name.to_lowercase(), t.name, t.color)),
                    Cell::Title { title, .. } if !title.is_empty() => Some((title.to_lowercase(), title, None)),
                    _ => None,
                };
                match key_name {
                    Some((k, name, color)) => {
                        map.entry(k).or_insert_with(|| (name, color, Vec::new())).2.push(idx);
                    }
                    None => none_items.push(idx),
                }
            }
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (k, (name, color, list)) in entries {
                groups.push(Group { key: Some(k), name, color, items: list });
            }
        }
    }

    if !keep_empty {
        groups.retain(|g| !g.items.is_empty());
    }
    if !none_items.is_empty() {
        groups.push(Group { key: None, name: format!("No {}", field.name), color: None, items: none_items });
    }
    groups
}

/// Sorts `indices` (indices into `items`) stably according to `sort_by` (`(field_id, descending)`).
/// Empty values always sort last, even when descending.
pub fn sort(indices: &mut [usize], items: &[Item], sort_by: &[(String, bool)], fields: &[Field]) {
    if sort_by.is_empty() {
        return;
    }
    let keys: Vec<(&Field, bool)> =
        sort_by.iter().filter_map(|(id, desc)| fields.iter().find(|f| f.id == *id).map(|f| (f, *desc))).collect();
    if keys.is_empty() {
        return;
    }
    // Precompute cells per sort key so sorting 2,000 items does no repeated lookups.
    let pre: Vec<Vec<Cell>> = keys.iter().map(|(f, _)| items.iter().map(|it| cell(it, f)).collect()).collect();
    indices.sort_by(|&a, &b| {
        for (k, &(field, desc)) in keys.iter().enumerate() {
            let ca = &pre[k][a];
            let cb = &pre[k][b];
            let ord = compare_cells(ca, cb, field, desc);
            if ord != Ordering::Equal {
                return ord;
            }
        }
        Ordering::Equal
    });
}

fn compare_cells(a: &Cell, b: &Cell, field: &Field, desc: bool) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    let ord = match (a, b) {
        (Cell::Number(x), Cell::Number(y)) => x.total_cmp(y),
        (Cell::Date(x), Cell::Date(y)) => x.cmp(y),
        (Cell::Text(x), Cell::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Cell::Title { title: x, .. }, Cell::Title { title: y, .. }) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Cell::Choice(x), Cell::Choice(y)) => {
            let pos = |id: &str| field.options.iter().position(|o| o.id == id);
            match (pos(&x.id), pos(&y.id)) {
                (Some(px), Some(py)) => px.cmp(&py),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
            }
        }
        (Cell::Iteration(x), Cell::Iteration(y)) => {
            x.start_date.cmp(&y.start_date).then_with(|| x.title.to_lowercase().cmp(&y.title.to_lowercase()))
        }
        (Cell::Repository(x), Cell::Repository(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Cell::Milestone(x), Cell::Milestone(y)) => x.title.to_lowercase().cmp(&y.title.to_lowercase()),
        (Cell::Parent(x), Cell::Parent(y)) => x.title.to_lowercase().cmp(&y.title.to_lowercase()),
        (Cell::IssueType(x), Cell::IssueType(y)) => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
        (Cell::SubIssues(x), Cell::SubIssues(y)) => {
            x.percent_completed.cmp(&y.percent_completed).then_with(|| x.completed.cmp(&y.completed))
        }
        (Cell::Assignees(x), Cell::Assignees(y)) => {
            let first = |v: &[Actor]| v.first().map(|u| u.login.to_lowercase()).unwrap_or_default();
            first(x).cmp(&first(y))
        }
        (Cell::Labels(x), Cell::Labels(y)) => {
            let first = |v: &[ProjectLabel]| v.first().map(|l| l.name.to_lowercase()).unwrap_or_default();
            first(x).cmp(&first(y))
        }
        (Cell::Choices(x), Cell::Choices(y)) => {
            let first = |v: &[Choice]| v.first().map(|c| c.name.to_lowercase()).unwrap_or_default();
            first(x).cmp(&first(y))
        }
        (Cell::Reviewers(x), Cell::Reviewers(y)) => {
            let first = |v: &[Reviewer]| v.first().map(|r| r.name.to_lowercase()).unwrap_or_default();
            first(x).cmp(&first(y))
        }
        (Cell::LinkedPrs(x), Cell::LinkedPrs(y)) => x.len().cmp(&y.len()),
        _ => Ordering::Equal,
    };
    if desc { ord.reverse() } else { ord }
}

/// Sums a number field over `indices`. Returns `None` if `field` is not numeric or no item has a number.
pub fn sum(items: &[Item], indices: &[usize], field: &Field) -> Option<f64> {
    if field.data_type != "NUMBER" {
        return None;
    }
    let mut total = 0.0;
    let mut any = false;
    for &idx in indices {
        if let Cell::Number(n) = cell(&items[idx], field) {
            total += n;
            any = true;
        }
    }
    any.then_some(total)
}

/// Formats a project number without needless trailing decimals (e.g. `3.0` -> `"3"`, `3.5` -> `"3.5"`).
pub fn format_number(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return format!("{}", n as i64);
    }
    let s = format!("{n:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use github::{
        graph::{Nodes, RepoName},
        projects::{Content, FieldRef, FieldValue},
    };

    use super::*;

    fn field(id: &str, name: &str, data_type: &str) -> Field {
        Field { id: id.into(), name: name.into(), data_type: data_type.into(), ..Default::default() }
    }

    fn choice(id: &str, name: &str, color: &str) -> Choice {
        Choice { id: id.into(), name: name.into(), color: color.into(), description: None }
    }

    fn item_with(id: &str, title: &str, fvs: Vec<FieldValue>) -> Item {
        Item {
            id: id.into(),
            kind: "ISSUE".into(),
            content: Some(Content {
                kind: "Issue".into(),
                number: Some(1),
                title: title.into(),
                state: Some("OPEN".into()),
                ..Default::default()
            }),
            field_values: Nodes { nodes: fvs.into_iter().map(Some).collect() },
            ..Default::default()
        }
    }

    fn fv_choice(field_id: &str, opt_id: &str, name: &str, color: &str) -> FieldValue {
        FieldValue {
            kind: "ProjectV2ItemFieldSingleSelectValue".into(),
            field: Some(FieldRef { id: field_id.into(), ..Default::default() }),
            option_id: Some(opt_id.into()),
            name: Some(name.into()),
            color: Some(color.into()),
            ..Default::default()
        }
    }

    fn fv_num(field_id: &str, n: f64) -> FieldValue {
        FieldValue {
            kind: "ProjectV2ItemFieldNumberValue".into(),
            field: Some(FieldRef { id: field_id.into(), ..Default::default() }),
            number: Some(n),
            ..Default::default()
        }
    }

    fn fv_text(field_id: &str, text: &str) -> FieldValue {
        FieldValue {
            kind: "ProjectV2ItemFieldTextValue".into(),
            field: Some(FieldRef { id: field_id.into(), ..Default::default() }),
            text: Some(text.into()),
            ..Default::default()
        }
    }

    fn fv_iter(field_id: &str, iter_id: &str, title: &str, start: &str) -> FieldValue {
        FieldValue {
            kind: "ProjectV2ItemFieldIterationValue".into(),
            field: Some(FieldRef { id: field_id.into(), ..Default::default() }),
            iteration_id: Some(iter_id.into()),
            title: Some(title.into()),
            start_date: Some(start.into()),
            duration: Some(14),
            ..Default::default()
        }
    }

    #[test]
    fn groups_single_select_in_option_order_and_respects_keep_empty() {
        let mut status = field("F_ST", "Status", "SINGLE_SELECT");
        status.options =
            vec![choice("O1", "Todo", "GRAY"), choice("O2", "In progress", "YELLOW"), choice("O3", "Done", "GREEN")];
        let items = vec![
            item_with("1", "A", vec![fv_choice("F_ST", "O3", "Done", "GREEN")]),
            item_with("2", "B", vec![]),
            item_with("3", "C", vec![fv_choice("F_ST", "O1", "Todo", "GRAY")]),
        ];
        let idx = [0, 1, 2];

        let compact = group(&items, &idx, &status, false);
        let names: Vec<_> = compact.iter().map(|g| (g.name.as_str(), g.items.clone())).collect();
        assert_eq!(names, [("Todo", vec![2]), ("Done", vec![0]), ("No Status", vec![1])]);

        let board = group(&items, &idx, &status, true);
        let names: Vec<_> = board.iter().map(|g| (g.name.as_str(), g.items.clone())).collect();
        assert_eq!(names, [("Todo", vec![2]), ("In progress", vec![]), ("Done", vec![0]), ("No Status", vec![1])]);
    }

    #[test]
    fn groups_iterations_completed_first_then_active_by_start_date() {
        let mut iter_f = field("F_IT", "Sprint", "ITERATION");
        iter_f.completed = vec![Iteration {
            id: "C1".into(),
            title: "Sprint 1".into(),
            start_date: "2026-11-01".into(),
            duration: 14,
        }];
        iter_f.iterations = vec![
            Iteration { id: "A2".into(), title: "Sprint 3".into(), start_date: "2026-12-15".into(), duration: 14 },
            Iteration { id: "A1".into(), title: "Sprint 2".into(), start_date: "2026-12-01".into(), duration: 14 },
        ];
        let items = vec![
            item_with("1", "A", vec![fv_iter("F_IT", "A2", "Sprint 3", "2026-12-15")]),
            item_with("2", "B", vec![fv_iter("F_IT", "C1", "Sprint 1", "2026-11-01")]),
            item_with("3", "C", vec![fv_iter("F_IT", "A1", "Sprint 2", "2026-12-01")]),
        ];
        let groups = group(&items, &[0, 1, 2], &iter_f, false);
        let names: Vec<_> = groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Sprint 1", "Sprint 2", "Sprint 3"]);
    }

    #[test]
    fn groups_assignees_and_labels_put_item_in_each_group() {
        let assignees_f = field("F_A", "Assignees", "ASSIGNEES");
        let mut it0 = item_with("1", "Multi", vec![]);
        it0.content.as_mut().unwrap().assignees = Nodes {
            nodes: vec![
                Some(Actor { login: "zoe".into(), ..Default::default() }),
                Some(Actor { login: "ada".into(), ..Default::default() }),
            ],
        };
        let it1 = item_with("2", "None", vec![]);
        let items = vec![it0, it1];
        let groups = group(&items, &[0, 1], &assignees_f, false);
        let summary: Vec<_> = groups.iter().map(|g| (g.name.as_str(), g.items.clone())).collect();
        assert_eq!(summary, [("ada", vec![0]), ("zoe", vec![0]), ("No Assignees", vec![1])]);
    }

    #[test]
    fn sorts_with_multiple_keys_empties_always_last_and_stable() {
        let mut status = field("F_ST", "Status", "SINGLE_SELECT");
        status.options = vec![choice("O1", "P0", "RED"), choice("O2", "P1", "ORANGE")];
        let est = field("F_EST", "Estimate", "NUMBER");
        let notes = field("F_N", "Notes", "TEXT");
        let items = vec![
            item_with("0", "Empty", vec![]),
            item_with("1", "P1-5", vec![fv_choice("F_ST", "O2", "P1", "ORANGE"), fv_num("F_EST", 5.0)]),
            item_with("2", "P0-2", vec![fv_choice("F_ST", "O1", "P0", "RED"), fv_num("F_EST", 2.0)]),
            item_with("3", "P0-8", vec![fv_choice("F_ST", "O1", "P0", "RED"), fv_num("F_EST", 8.0)]),
            item_with("4", "P0-none", vec![fv_choice("F_ST", "O1", "P0", "RED")]),
        ];
        let mut idx = vec![0, 1, 2, 3, 4];
        sort(&mut idx, &items, &[("F_ST".into(), false), ("F_EST".into(), true)], &[status.clone(), est.clone()]);
        // P0 first (sorted by Estimate DESC, empty last -> 3, 2, 4), then P1 (1), then empty Status (0) last.
        assert_eq!(idx, [3, 2, 4, 1, 0]);

        // Descending text still keeps empties last and ignores case.
        let text_items = vec![
            item_with("0", "a", vec![]),
            item_with("1", "b", vec![fv_text("F_N", "beta")]),
            item_with("2", "c", vec![fv_text("F_N", "Alpha")]),
        ];
        let mut tidx = vec![0, 1, 2];
        sort(&mut tidx, &text_items, &[("F_N".into(), true)], &[notes]);
        assert_eq!(tidx, [1, 2, 0]);
    }

    #[test]
    fn built_in_cells_come_from_content_and_sums_numbers() {
        let repo_f = field("F_R", "Repository", "REPOSITORY");
        let est_f = field("F_E", "Estimate", "NUMBER");
        let mut it0 = item_with("1", "One", vec![fv_num("F_E", 3.5)]);
        it0.content.as_mut().unwrap().repository =
            Some(RepoName { name_with_owner: "acme/rocket".into(), ..Default::default() });
        let it1 = item_with("2", "Two", vec![fv_num("F_E", 2.5)]);
        let items = vec![it0, it1];

        assert_eq!(cell(&items[0], &repo_f), Cell::Repository("acme/rocket".into()));
        assert_eq!(cell(&items[1], &repo_f), Cell::Empty);
        assert_eq!(sum(&items, &[0, 1], &est_f), Some(6.0));
        assert_eq!(sum(&items, &[0, 1], &repo_f), None);
        assert_eq!(format_number(6.0), "6");
        assert_eq!(format_number(3.5), "3.5");
    }
}
