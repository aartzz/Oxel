//! Gists: the lists of them, and one with its files, revisions, forks and comments.

mod form;
mod gist;
mod list;

use std::ops::Range;

use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState};
use sync::{Action, gists::GistChange};
use ui::{ActiveLook, Octicon, Palette, color, octicon};

use crate::{
    bits::{hstack, tag},
    hub,
};

pub use form::{GistForm, new_gist_with};
pub use gist::GistPage;
pub use list::GistsPage;

gpui_kit::actions!(gists, [Next, Previous, OpenGist, Send, Leave, Refresh]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Gists && !Input");
    let page = Some("Gists");
    vec![
        key("home", crate::keys::FirstRow, Some("GistList && !Input"), "First gist", "Gists"),
        key("end", crate::keys::LastRow, Some("GistList && !Input"), "Last loaded gist", "Gists"),
        key("j", Next, nav, "Next gist", "Gists"),
        key("down", Next, nav, "Next gist", "Gists"),
        key("k", Previous, nav, "Previous gist", "Gists"),
        key("up", Previous, nav, "Previous gist", "Gists"),
        key("enter", OpenGist, nav, "Open gist", "Gists"),
        key("cmd-enter", Send, page, "Send", "Gists"),
        key("cmd-enter", Send, Some("GistForm"), "Send", "Gists"),
        key("escape", Leave, Some("GistForm > Input"), "Go back", "Gists"),
        key("cmd-r", Refresh, page, "Refresh", "Gists"),
        key("escape", Leave, Some("Gists > Input"), "Go back", "Gists"),
        key("escape", Leave, page, "Go back", "Gists"),
    ]
}

/// Colors for the pieces of each line.
type Colors = Vec<Vec<(Range<usize>, Hsla)>>;

/// Longer lines are cut: one line of 200,000 characters would stall drawing.
const MAX_LINE: usize = 2_000;
const MAX_COLORED: usize = 15_000;

/// The lines of a file as they are drawn.
fn lines_of(text: &str) -> Vec<String> {
    let line = |line: &str| {
        let mut shown = line[..line.floor_char_boundary(MAX_LINE)].replace('\t', "    ");
        if line.len() > MAX_LINE {
            shown.push('…');
        }
        shown
    };
    text.lines().map(line).collect()
}

/// A line of code with its number, which wraps if it is long.
fn code_line(number: usize, code: impl IntoElement, cx: &App) -> Div {
    let (p, look) = (cx.palette(), cx.look());
    let height = px(f32::from(look.code_size) * 1.667);
    div()
        .w_full()
        .flex()
        .font_family(look.code_font.clone())
        .font_features(look.code_features())
        .text_size(look.code_size)
        .line_height(height)
        .child(
            div()
                .flex_none()
                .w(px(56.))
                .pr(px(12.))
                .text_right()
                .text_color(color(p.fg_muted))
                .child(number.to_string()),
        )
        .child(div().flex_1().min_w_0().min_h(height).pr(px(16.)).child(code))
}

/// "Secret" for a gist that no list shows to others.
fn secret_tag(public: bool, p: &Palette) -> Option<Div> {
    (!public).then(|| tag("Secret", p.fg_muted, p.border_default))
}

/// An icon with a number, such as how many files there are.
fn fact(icon: Octicon, text: String, p: &Palette) -> Div {
    hstack(4.).flex_none().child(octicon(icon, p.fg_muted).size(px(14.))).child(text)
}

/// Changes of gists that GitHub refused, with what they were. All of them, or those of one gist.
fn refused_changes(account: u64, only: Option<&str>, cx: &App) -> Vec<(OutboxEntry, String)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    let failed = entries.into_iter().filter(|entry| entry.state == OutboxState::Failed);
    let ours = failed.filter_map(|entry| {
        let Action::Gist { change } = serde_json::from_str(&entry.action).ok()? else { return None };
        let (id, words) = match &change {
            GistChange::Create { .. } => (None, "Gist not created"),
            GistChange::Edit { id, .. } => (Some(id), "Gist not changed"),
            GistChange::Delete { id } => (Some(id), "Gist not deleted"),
            GistChange::Star { id, .. } => (Some(id), "Star not changed"),
            GistChange::Fork { id } => (Some(id), "Gist not forked"),
            GistChange::Comment { id, .. } => (Some(id), "Comment not sent"),
            GistChange::DeleteComment { id, .. } => (Some(id), "Comment not deleted"),
        };
        (only.is_none() || only == id.map(String::as_str)).then(|| (entry, words.to_string()))
    });
    ours.collect()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn lines_are_cut_and_tabs_are_wide() {
        assert_eq!(lines_of("a\n\tb\r\n"), ["a", "    b"]);
        assert_eq!(lines_of(&"ä".repeat(5_000))[0].chars().count(), 1_001);
    }
}
