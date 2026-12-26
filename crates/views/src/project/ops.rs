//! Pure helpers for project edits: number parsing, add-item parsing, and board drop decisions.

use github::projects::{Field, Item, Iteration, Value as FieldVal};
use sync::projects::{NewValue, ProjectChange};

use super::dates::{format_iso_day, parse_day};
use crate::Route;

/// True when an item is an optimistic pending addition not yet confirmed by GitHub.
pub fn is_pending(item_id: &str) -> bool {
    item_id.starts_with("pending:")
}

/// Parses a user-entered number accepting either `.` or `,` as the decimal separator.
/// Returns a canonical dot-separated string suitable for `NewValue::Number`.
pub fn parse_number_input(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace(',', ".");
    let parsed: f64 = normalized.parse().ok()?;
    parsed.is_finite().then_some(normalized)
}

/// What the "+ Add item" input will create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddTarget {
    Issue { repo: String, number: u64 },
    Draft { title: String },
}

/// Returns `Some("owner/name")` when every item with a repository belongs to the same repository.
pub fn single_project_repo(items: &[Item]) -> Option<String> {
    let mut found: Option<&str> = None;
    for item in items {
        let Some(repo) = item.content.as_ref().and_then(|c| c.repository.as_ref()) else { continue };
        if repo.name_with_owner.is_empty() {
            continue;
        }
        match found {
            None => found = Some(&repo.name_with_owner),
            Some(prev) if prev.eq_ignore_ascii_case(&repo.name_with_owner) => {}
            Some(_) => return None,
        }
    }
    found.map(str::to_string)
}

/// Parses "+ Add item" text into either an existing issue/PR reference or a new draft title.
/// Understands github.com issue/PR URLs, `owner/repo#123`, and `#123` (when `single_repo` is known).
pub fn parse_add_input(raw: &str, single_repo: Option<&str>) -> Option<AddTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(Route::Issue { repo, number } | Route::Pull { repo, number, .. }) =
        Route::from_url(trimmed).map(|r| r.split().0)
    {
        return Some(AddTarget::Issue { repo, number });
    }
    if let Some((repo_part, num_part)) = trimmed.split_once('#')
        && !num_part.is_empty()
        && let Ok(number) = num_part.parse::<u64>()
        && number > 0
    {
        if repo_part.is_empty() {
            if let Some(repo) = single_repo {
                return Some(AddTarget::Issue { repo: repo.to_string(), number });
            }
        } else if let Some((owner, name)) = repo_part.split_once('/')
            && !owner.is_empty()
            && !name.is_empty()
            && !name.contains('/')
            && !repo_part.chars().any(char::is_whitespace)
        {
            return Some(AddTarget::Issue { repo: repo_part.to_string(), number });
        }
    }
    Some(AddTarget::Draft { title: trimmed.to_string() })
}

/// Builds the `NewValue` for setting a single-select or iteration field to `option_or_iter_id`.
pub fn field_new_value(field: &Field, value_id: &str) -> Option<NewValue> {
    match field.data_type.as_str() {
        "SINGLE_SELECT" => Some(NewValue::Choice(value_id.to_string())),
        "ITERATION" => Some(NewValue::Iteration(value_id.to_string())),
        _ => None,
    }
}

/// Parameters for computing the `ProjectChange`s when dropping a card on a board.
pub struct DropSpec<'a> {
    pub item_id: &'a str,
    pub project_order: &'a [String],
    pub col_field: Option<&'a Field>,
    pub from_col: &'a Option<String>,
    pub to_col: &'a Option<String>,
    pub lane_field: Option<&'a Field>,
    pub from_lane: &'a Option<String>,
    pub to_lane: &'a Option<String>,
    pub target_col_items: &'a [String],
    pub drop_index: usize,
    pub sorted: bool,
}

/// Computes the exact list of `ProjectChange`s needed when dropping a card on a board column/lane.
/// Returns an empty list if the drop is invalid (non-editable field) or lands in the same spot.
pub fn drop_changes(spec: &DropSpec<'_>) -> Vec<ProjectChange> {
    let col_changed = spec.to_col != spec.from_col;
    let lane_changed = spec.lane_field.is_some() && spec.to_lane != spec.from_lane;

    if col_changed && !spec.col_field.is_some_and(Field::editable) {
        return Vec::new();
    }
    if lane_changed && !spec.lane_field.is_some_and(Field::editable) {
        return Vec::new();
    }

    let mut changes = Vec::new();
    if col_changed && let Some(cf) = spec.col_field {
        match spec.to_col {
            Some(val_id) => {
                let Some(value) = field_new_value(cf, val_id) else { return Vec::new() };
                changes.push(ProjectChange::Set { item: spec.item_id.into(), field: cf.id.clone(), value });
            }
            None => {
                changes.push(ProjectChange::Clear { item: spec.item_id.into(), field: cf.id.clone() });
            }
        }
    }
    if lane_changed && let Some(lf) = spec.lane_field {
        match spec.to_lane {
            Some(val_id) => {
                let Some(value) = field_new_value(lf, val_id) else { return Vec::new() };
                changes.push(ProjectChange::Set { item: spec.item_id.into(), field: lf.id.clone(), value });
            }
            None => {
                changes.push(ProjectChange::Clear { item: spec.item_id.into(), field: lf.id.clone() });
            }
        }
    }

    if spec.sorted || spec.target_col_items.is_empty() {
        return changes;
    }

    let same_cell = !col_changed && !lane_changed;
    let cur_pos = spec.target_col_items.iter().position(|id| id == spec.item_id);
    if same_cell && cur_pos.is_some_and(|p| spec.drop_index == p || spec.drop_index == p + 1) {
        return changes;
    }

    let remaining: Vec<&String> = spec.target_col_items.iter().filter(|id| id.as_str() != spec.item_id).collect();
    if remaining.is_empty() {
        return changes;
    }
    let ins = match cur_pos {
        Some(p) if p < spec.drop_index => spec.drop_index.saturating_sub(1),
        _ => spec.drop_index,
    }
    .min(remaining.len());

    // GitHub doesn't know a card yet that is still being added.
    let known = |id: &&&String| !is_pending(id);
    let after = if let Some(above) = remaining[..ins].iter().rev().find(known) {
        Some((*above).clone())
    } else {
        // On top: right after the item that comes before the card below in the project's own order.
        let Some(below) = remaining[ins..].iter().find(known) else { return changes };
        spec.project_order.iter().position(|id| id == *below).and_then(|pos| {
            spec.project_order[..pos].iter().rev().find(|id| id.as_str() != spec.item_id && !is_pending(id)).cloned()
        })
    };
    changes.push(ProjectChange::Move { item: spec.item_id.into(), after });
    changes
}

/// Computes `ProjectChange::Move` for "Move to top" (`top = true`) or "Move to bottom"
/// (`top = false`) in the project's order. Never picks a `pending:` id as `after`, never moves
/// to top when only pending items exist, and returns `None` when the item is pending or already
/// at that end among confirmed items.
pub fn move_to_end(item_id: &str, project_order: &[String], top: bool) -> Option<ProjectChange> {
    if is_pending(item_id) {
        return None;
    }
    let known: Vec<&str> = project_order.iter().map(String::as_str).filter(|id| !is_pending(id)).collect();
    let pos = known.iter().position(|&id| id == item_id)?;
    if top {
        if pos == 0 {
            return None;
        }
        Some(ProjectChange::Move { item: item_id.into(), after: None })
    } else {
        if pos + 1 >= known.len() {
            return None;
        }
        let last = *known.last()?;
        Some(ProjectChange::Move { item: item_id.into(), after: Some(last.into()) })
    }
}

/// Which part of a bar in the roadmap is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPart {
    Start,
    End,
    Whole,
}

/// Where a bar is after `by` days. An end never passes the other one.
pub fn moved_bar((start, end): (i64, i64), part: BarPart, by: i64) -> (i64, i64) {
    match part {
        BarPart::Start => ((start + by).min(end), end),
        BarPart::End => (start, (end + by).max(start)),
        BarPart::Whole => (start + by, end + by),
    }
}

/// Whether a bar can be pulled at its start or end: only a date can be any day.
pub fn can_pull(item: &Item, field: Option<&Field>) -> bool {
    field.is_some_and(|f| item.takes(f) && f.data_type == "DATE")
}

/// Whether the bar as a whole can be moved: every field it comes from can be written.
pub fn can_move_bar(item: &Item, start: Option<&Field>, target: Option<&Field>) -> bool {
    let fields = [start, target];
    let mut fields = fields.iter().flatten().peekable();
    fields.peek().is_some() && fields.all(|f| item.takes(f))
}

/// What to change when a bar in the roadmap was moved. A single day gets longer by getting the
/// other date too. An iteration snaps to the one that lies where the bar was dropped.
pub fn bar_changes(
    item: &Item,
    start: Option<&Field>,
    target: Option<&Field>,
    dates: (i64, i64),
    part: BarPart,
    by: i64,
) -> Vec<ProjectChange> {
    let (from, to) = moved_bar(dates, part, by);
    if (from, to) == dates {
        return vec![];
    }
    let mut out: Vec<ProjectChange> = vec![];
    for (field, day, held) in [(start, from, BarPart::Start), (target, to, BarPart::End)] {
        let Some(field) = field.filter(|f| item.takes(f)) else { continue };
        let old = item.value(&field.id);
        let value = match (field.data_type.as_str(), old) {
            ("DATE", old) => {
                // Moving the whole bar doesn't invent a date that was never set.
                if old.is_none() && part != held {
                    continue;
                }
                let new = format_iso_day(day);
                if matches!(old, Some(FieldVal::Date(old)) if old.get(..10) == Some(new.as_str())) {
                    continue;
                }
                NewValue::Date(new)
            }
            ("ITERATION", Some(FieldVal::Iteration { id, .. })) if part == BarPart::Whole => {
                let middle = from + (to - from) / 2;
                let lies = |i: &&Iteration| {
                    parse_day(&i.start_date)
                        .is_some_and(|start| (start..start + i64::from(i.duration.max(1))).contains(&middle))
                };
                match field.iterations.iter().chain(&field.completed).find(lies) {
                    Some(new) if new.id != id => NewValue::Iteration(new.id.clone()),
                    _ => continue,
                }
            }
            _ => continue,
        };
        let change = ProjectChange::Set { item: item.id.clone(), field: field.id.clone(), value };
        if !out.contains(&change) {
            out.push(change);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ss_field(id: &str, name: &str, editable: bool) -> Field {
        Field {
            id: id.into(),
            name: name.into(),
            data_type: "SINGLE_SELECT".into(),
            is_issue_field: !editable,
            ..Default::default()
        }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn parses_numbers_with_dot_or_comma() {
        assert_eq!(parse_number_input("42"), Some("42".into()));
        assert_eq!(parse_number_input("3,5"), Some("3.5".into()));
        assert_eq!(parse_number_input(" -1.25 "), Some("-1.25".into()));
        assert_eq!(parse_number_input(""), None);
        assert_eq!(parse_number_input("abc"), None);
        assert_eq!(parse_number_input("NaN"), None);
    }

    #[test]
    fn parses_add_item_inputs() {
        assert_eq!(
            parse_add_input("https://github.com/acme/rocket/issues/12", None),
            Some(AddTarget::Issue { repo: "acme/rocket".into(), number: 12 })
        );
        assert_eq!(
            parse_add_input("https://github.com/acme/rocket/pull/42/files", None),
            Some(AddTarget::Issue { repo: "acme/rocket".into(), number: 42 })
        );
        assert_eq!(
            parse_add_input("acme/rocket#7", None),
            Some(AddTarget::Issue { repo: "acme/rocket".into(), number: 7 })
        );
        assert_eq!(
            parse_add_input("#19", Some("acme/rocket")),
            Some(AddTarget::Issue { repo: "acme/rocket".into(), number: 19 })
        );
        assert_eq!(parse_add_input("#19", None), Some(AddTarget::Draft { title: "#19".into() }));
        assert_eq!(
            parse_add_input("Investigate telemetry spike", Some("acme/rocket")),
            Some(AddTarget::Draft { title: "Investigate telemetry spike".into() })
        );
        assert_eq!(parse_add_input("   ", Some("acme/rocket")), None);
    }

    #[test]
    fn never_lands_after_a_card_that_github_does_not_know() {
        let status = ss_field("F_ST", "Status", true);
        let order = s(&["A", "B", "pending:New"]);
        let drop = |target: &[&str], drop_index| {
            drop_changes(&DropSpec {
                item_id: "A",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O2".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &s(target),
                drop_index,
                sorted: false,
            })
        };
        let last = drop(&["B", "pending:New"], 2);
        assert_eq!(last.last(), Some(&ProjectChange::Move { item: "A".into(), after: Some("B".into()) }));
        assert_eq!(drop(&["pending:New"], 1).len(), 1, "only the column changes");
    }

    #[test]
    fn drop_changes_handles_same_column_other_column_sorted_empty_and_swimlanes() {
        let status = ss_field("F_ST", "Status", true);
        let prio = ss_field("F_PR", "Priority", true);
        let ro = ss_field("F_RO", "Severity", false);
        let order = s(&["A", "B", "C", "D", "E"]);
        let col_a = s(&["A", "C", "E"]);
        let col_b = s(&["B", "D"]);

        // Same column: same place -> nothing.
        assert!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O1".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_a,
                drop_index: 1,
                sorted: false,
            })
            .is_empty()
        );
        assert!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O1".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_a,
                drop_index: 2,
                sorted: false,
            })
            .is_empty()
        );

        // Same column: move E up to top (above A, which is index 0 in project_order -> after: None).
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "E",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O1".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_a,
                drop_index: 0,
                sorted: false,
            }),
            vec![ProjectChange::Move { item: "E".into(), after: None }]
        );

        // Same column: move A down to bottom (after E).
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "A",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O1".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_a,
                drop_index: 3,
                sorted: false,
            }),
            vec![ProjectChange::Move { item: "A".into(), after: Some("E".into()) }]
        );

        // Other column: middle (between B and D -> after B).
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O2".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_b,
                drop_index: 1,
                sorted: false,
            }),
            vec![
                ProjectChange::Set { item: "C".into(), field: "F_ST".into(), value: NewValue::Choice("O2".into()) },
                ProjectChange::Move { item: "C".into(), after: Some("B".into()) },
            ]
        );

        // Other column: on top of B (preceded by A in project_order -> after: Some("A")).
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O2".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_b,
                drop_index: 0,
                sorted: false,
            }),
            vec![
                ProjectChange::Set { item: "C".into(), field: "F_ST".into(), value: NewValue::Choice("O2".into()) },
                ProjectChange::Move { item: "C".into(), after: Some("A".into()) },
            ]
        );

        // Other column: empty target -> only Set.
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O3".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &[],
                drop_index: 0,
                sorted: false,
            }),
            vec![ProjectChange::Set { item: "C".into(), field: "F_ST".into(), value: NewValue::Choice("O3".into()) }]
        );

        // Sorted view -> only Set, no Move.
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O2".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &col_b,
                drop_index: 1,
                sorted: true,
            }),
            vec![ProjectChange::Set { item: "C".into(), field: "F_ST".into(), value: NewValue::Choice("O2".into()) }]
        );

        // Drop to "No Status" -> Clear + Move.
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &None,
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &[],
                drop_index: 0,
                sorted: false,
            }),
            vec![ProjectChange::Clear { item: "C".into(), field: "F_ST".into() }]
        );

        // Swimlane: changing both column and lane sets both fields.
        assert_eq!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&status),
                from_col: &Some("O1".into()),
                to_col: &Some("O2".into()),
                lane_field: Some(&prio),
                from_lane: &Some("P0".into()),
                to_lane: &Some("P1".into()),
                target_col_items: &[],
                drop_index: 0,
                sorted: false,
            }),
            vec![
                ProjectChange::Set { item: "C".into(), field: "F_ST".into(), value: NewValue::Choice("O2".into()) },
                ProjectChange::Set { item: "C".into(), field: "F_PR".into(), value: NewValue::Choice("P1".into()) },
            ]
        );

        // Non-editable field rejects drop.
        assert!(
            drop_changes(&DropSpec {
                item_id: "C",
                project_order: &order,
                col_field: Some(&ro),
                from_col: &Some("O1".into()),
                to_col: &Some("O2".into()),
                lane_field: None,
                from_lane: &None,
                to_lane: &None,
                target_col_items: &[],
                drop_index: 0,
                sorted: false,
            })
            .is_empty()
        );
    }

    #[test]
    fn move_to_end_skips_pending_and_noops_at_ends() {
        let order = s(&["A", "B", "C"]);
        assert_eq!(move_to_end("A", &order, true), None);
        assert_eq!(move_to_end("C", &order, true), Some(ProjectChange::Move { item: "C".into(), after: None }));
        assert_eq!(move_to_end("C", &order, false), None);
        assert_eq!(
            move_to_end("A", &order, false),
            Some(ProjectChange::Move { item: "A".into(), after: Some("C".into()) })
        );

        // Trailing pending item is ignored; B is already last among confirmed items.
        let with_pending = s(&["pending:First", "A", "B", "pending:Last"]);
        assert_eq!(move_to_end("A", &with_pending, true), None);
        assert_eq!(move_to_end("B", &with_pending, false), None);
        assert_eq!(
            move_to_end("A", &with_pending, false),
            Some(ProjectChange::Move { item: "A".into(), after: Some("B".into()) })
        );
        assert_eq!(move_to_end("B", &with_pending, true), Some(ProjectChange::Move { item: "B".into(), after: None }));

        // Only pending neighbors: never falls back to after: None (moving to top).
        let only_pending = s(&["A", "pending:New"]);
        assert_eq!(move_to_end("A", &only_pending, false), None);
        assert_eq!(move_to_end("A", &only_pending, true), None);
        assert_eq!(move_to_end("pending:New", &only_pending, true), None);
        assert_eq!(move_to_end("pending:New", &only_pending, false), None);
    }

    fn dated(id: &str, values: &[(&str, serde_json::Value)]) -> Item {
        let nodes: Vec<_> = values
            .iter()
            .map(|(field, value)| {
                let mut value = value.clone();
                value["field"] = serde_json::json!({ "id": field });
                value
            })
            .collect();
        serde_json::from_value(serde_json::json!({ "id": id, "type": "ISSUE", "fieldValues": { "nodes": nodes } }))
            .unwrap()
    }

    #[test]
    fn bars_move_as_a_whole_and_at_both_ends() {
        let field = |id: &str, kind: &str| Field { id: id.into(), data_type: kind.into(), ..Default::default() };
        let date = |day: &str| serde_json::json!({ "__typename": "ProjectV2ItemFieldDateValue", "date": day });
        let (start, target) = (field("S", "DATE"), field("T", "DATE"));
        let day = |text: &str| parse_day(text).unwrap();
        let set = |field: &str, day: &str| ProjectChange::Set {
            item: "A".into(),
            field: field.into(),
            value: NewValue::Date(day.into()),
        };
        let both = dated("A", &[("S", date("2026-03-02")), ("T", date("2026-03-06"))]);
        let dates = (day("2026-03-02"), day("2026-03-06"));
        let go = |item: &Item, dates, part, by| bar_changes(item, Some(&start), Some(&target), dates, part, by);
        assert_eq!(go(&both, dates, BarPart::Whole, 3), [set("S", "2026-03-05"), set("T", "2026-03-09")]);
        assert_eq!(go(&both, dates, BarPart::End, 1), [set("T", "2026-03-07")]);
        assert_eq!(go(&both, dates, BarPart::Start, -1), [set("S", "2026-03-01")]);
        assert_eq!(go(&both, dates, BarPart::Start, 30), [set("S", "2026-03-06")], "the start stops at the end");
        assert!(go(&both, dates, BarPart::Whole, 0).is_empty());

        let one = dated("A", &[("T", date("2026-03-06"))]);
        let dates = (day("2026-03-06"), day("2026-03-06"));
        assert_eq!(go(&one, dates, BarPart::Whole, 1), [set("T", "2026-03-07")], "no start is made up");
        assert_eq!(go(&one, dates, BarPart::Start, -2), [set("S", "2026-03-04")]);

        let sprints = Field {
            iterations: [("1", "2026-03-02"), ("2", "2026-03-16")]
                .map(|(id, from)| Iteration {
                    id: id.into(),
                    start_date: from.into(),
                    duration: 7,
                    ..Default::default()
                })
                .to_vec(),
            ..field("I", "ITERATION")
        };
        let value = serde_json::json!({
            "__typename": "ProjectV2ItemFieldIterationValue", "iterationId": "1", "title": "One",
            "startDate": "2026-03-02", "duration": 7,
        });
        let item = dated("A", &[("I", value)]);
        let dates = (day("2026-03-02"), day("2026-03-08"));
        let go = |by| bar_changes(&item, Some(&sprints), Some(&sprints), dates, BarPart::Whole, by);
        let second = NewValue::Iteration("2".into());
        assert_eq!(go(12), [ProjectChange::Set { item: "A".into(), field: "I".into(), value: second }], "sent once");
        assert!(go(7).is_empty(), "a break is no iteration");
        assert!(!can_pull(&item, Some(&sprints)) && can_pull(&item, Some(&start)));
        assert!(can_move_bar(&item, Some(&start), None) && !can_move_bar(&item, None, None));
    }
}
