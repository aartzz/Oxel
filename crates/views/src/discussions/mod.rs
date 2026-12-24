//! A repository's discussions: the list and the page of one.

mod list;
mod new;
mod page;
mod talk;

use gpui_kit::{prelude::*, *};
use sync::discussions::{Filter, Sort};
use ui::{Palette, color};

pub use list::DiscussionsPage;
pub use new::NewDiscussionPage;
pub use page::DiscussionPage;

use crate::terms;

/// Saved answers younger than this are shown without asking again.
const FRESH: u64 = 30;
/// Below this, what is beside the content goes above it.
const NARROW_AT: f32 = 900.;

/// Reads what github.com's search field says, such as `is:open sort:top engine`.
fn filter(text: &str, category: Option<(String, String)>) -> Filter {
    let mut filter = Filter { category, ..Default::default() };
    let mut words = vec![];
    for term in terms::terms(text) {
        match term.to_ascii_lowercase().as_str() {
            "is:open" | "state:open" => filter.open = Some(true),
            "is:closed" | "state:closed" => filter.open = Some(false),
            "is:answered" => filter.answered = Some(true),
            "is:unanswered" => filter.answered = Some(false),
            sort if sort.starts_with("sort:") => {
                filter.sort = match &sort[5..] {
                    "top" => Sort::Top,
                    "date_created" | "created" | "created-desc" => Sort::Newest,
                    _ => Sort::Active,
                }
            }
            _ => words.push(term),
        }
    }
    filter.words = words.join(" ");
    filter
}

/// Puts one of a group of terms into the text instead of the others, or none of them.
fn with(text: &str, group: &[&str], new: Option<&str>) -> String {
    let new: Vec<String> = new.map(String::from).into_iter().collect();
    terms::replace(text, |term| group.iter().any(|old| old.eq_ignore_ascii_case(term)), &new)
}

/// A category's emoji on a tile, as in github.com's lists.
fn emoji_tile(emoji: &str, size: f32, p: &Palette) -> Div {
    let emoji = if emoji.is_empty() { "💬" } else { emoji };
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(6.))
        .bg(color(p.bg_neutral_muted))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size / 2.))
        .child(emoji.to_string())
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_text_becomes_a_filter() {
        let found = filter("is:open is:answered sort:top slow label:\"a b\"", None);
        assert_eq!((found.open, found.answered, found.sort), (Some(true), Some(true), Sort::Top));
        assert_eq!(found.words, "slow label:\"a b\"");
        assert_eq!(filter("", None), Filter::default());
        assert_eq!(filter("sort:date_created", None).sort, Sort::Newest);
    }

    #[test]
    fn one_term_replaces_its_group() {
        let states = ["is:open", "is:closed"];
        assert_eq!(with("is:open a", &states, Some("is:closed")), "is:closed a");
        assert_eq!(with("is:open a", &states, None), "a");
        assert_eq!(with("a", &states, Some("is:open")), "a is:open");
    }
}
