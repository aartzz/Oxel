//! Changing the value of a field, the same in a project's table and beside an issue.

use std::collections::HashSet;

use github::projects::{Field, Value};
use gpui_kit::Rgba;
use sync::projects::{NewValue, ProjectChange};
use ui::{Octicon, Palette};

use super::{
    cells::{format_date, option_colors},
    dates::{format_iso_day, parse_day, parse_user_date, today_day},
    model,
    ops::parse_number_input,
};
use crate::picker::{PickerItem, PickerVisual};

pub fn option_rgb(color_name: &str, p: &Palette) -> u32 {
    let (_, _, fg) = option_colors(color_name, p);
    let rgba: Rgba = fg.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0) as u32;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0) as u32;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0) as u32;
    (r << 16) | (g << 8) | b
}

pub fn iteration_range_label(start_date: &str, duration: u32) -> String {
    let start_label = format_date(start_date);
    if let Some(s) = parse_day(start_date) {
        let end = s + i64::from(duration.max(1)) - 1;
        let end_label = format_date(&format_iso_day(end));
        format!("{start_label} – {end_label}")
    } else {
        start_label
    }
}

/// What a field can be set to in a menu. Nothing for fields that are typed.
pub fn field_choices(field: &Field, p: &Palette) -> Vec<PickerItem> {
    match field.data_type.as_str() {
        "SINGLE_SELECT" | "MULTI_SELECT" => field
            .options
            .iter()
            .map(|opt| PickerItem {
                id: opt.id.clone(),
                title: opt.name.clone(),
                detail: opt.description.clone().filter(|d| !d.is_empty()),
                visual: PickerVisual::Color(option_rgb(&opt.color, p)),
            })
            .collect(),
        "ITERATION" => {
            let mut active = field.iterations.clone();
            active.sort_by(|a, b| a.start_date.cmp(&b.start_date));
            let mut completed = field.completed.clone();
            completed.sort_by(|a, b| a.start_date.cmp(&b.start_date));
            active
                .into_iter()
                .chain(completed)
                .map(|it| PickerItem {
                    id: it.id,
                    title: it.title,
                    detail: Some(iteration_range_label(&it.start_date, it.duration)),
                    visual: PickerVisual::Icon(Octicon::Iterations),
                })
                .collect()
        }
        _ => vec![],
    }
}

/// What is ticked in that menu.
pub fn chosen_ids(value: Option<Value>) -> Vec<String> {
    match value {
        Some(Value::Choice { id, .. } | Value::Iteration { id, .. }) => vec![id],
        Some(Value::Choices(list)) => list.into_iter().map(|c| c.id).collect(),
        _ => vec![],
    }
}

/// What a field for typing starts with.
pub fn typed_text(value: Option<Value>) -> String {
    match value {
        Some(Value::Text(text)) => text,
        Some(Value::Number(n)) => model::format_number(n),
        Some(Value::Date(d)) => d.get(0..10).unwrap_or(&d).to_string(),
        _ => String::new(),
    }
}

/// The change that a closed menu asks for, if it asks for one.
pub fn chosen_change(
    item: &str,
    field: &str,
    data_type: &str,
    before: &[String],
    chosen: &[String],
) -> Option<ProjectChange> {
    let set = |ids: &[String]| ids.iter().cloned().collect::<HashSet<_>>();
    if set(before) == set(chosen) {
        return None;
    }
    let (item, field) = (item.to_string(), field.to_string());
    let Some(first) = chosen.first().cloned() else { return Some(ProjectChange::Clear { item, field }) };
    let value = match data_type {
        "SINGLE_SELECT" => NewValue::Choice(first),
        "MULTI_SELECT" => NewValue::Choices(chosen.to_vec()),
        "ITERATION" => NewValue::Iteration(first),
        _ => return None,
    };
    Some(ProjectChange::Set { item, field, value })
}

/// Reads what was typed, or says what is wrong with it.
pub fn parse_typed(field: &Field, typed: &str) -> Result<NewValue, &'static str> {
    match field.data_type.as_str() {
        "NUMBER" => parse_number_input(typed).map(NewValue::Number).ok_or("Not a number"),
        "DATE" => parse_user_date(typed, today_day()).map(NewValue::Date).ok_or("Not a date"),
        _ => Ok(NewValue::Text(typed.into())),
    }
}
