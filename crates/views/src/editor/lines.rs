//! Lists that go on by themselves, their levels, and what pasting makes of links and cells.

use std::ops::Range;

use super::{EditResult, apply_completion, clamp_range, slash::in_code};

/// How a line of a list or quote begins.
struct Start<'a> {
    /// Spaces and `>` before the marker.
    before: &'a str,
    /// `- `, `3. `, or nothing in a plain quote.
    marker: &'a str,
    task: bool,
    rest: &'a str,
}

fn start(line: &str) -> Option<Start<'_>> {
    let inner = line.trim_start_matches([' ', '\t', '>']);
    let before = &line[..line.len() - inner.len()];
    let digits = inner.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if ["- ", "* ", "+ "].iter().any(|m| inner.starts_with(m)) {
        2
    } else if (1..=9).contains(&digits) && [". ", ") "].iter().any(|m| inner[digits..].starts_with(m)) {
        digits + 2
    } else {
        0
    };
    if marker == 0 && !before.contains('>') {
        return None;
    }
    let (marker, rest) = inner.split_at(marker);
    let task = !marker.is_empty() && ["[ ] ", "[x] ", "[X] "].iter().any(|t| rest.starts_with(t));
    Some(Start { before, marker, task, rest: if task { &rest[4..] } else { rest } })
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// What Return does in a list or a quote: the next line of it, or its end if this one is empty.
/// `None` where Return is just Return.
pub fn next_line(text: &str, range: Range<usize>) -> Option<EditResult> {
    let range = clamp_range(text, range);
    let from = line_start(text, range.start);
    if in_code(text, from) {
        return None;
    }
    let end = text[range.start..].find('\n').map_or(text.len(), |i| range.start + i);
    let Start { before, marker, task, rest } = start(&text[from..end])?;
    let head = before.len() + marker.len() + if task { 4 } else { 0 };
    // Before the words, Return makes room above.
    if range.start < from + head {
        return None;
    }
    if rest.trim().is_empty() {
        return Some(apply_completion(text, from..end, ""));
    }
    let marker = match marker.trim_end_matches(['.', ')', ' ']).parse::<u64>() {
        Ok(n) => format!("{}{}", n + 1, &marker[marker.len() - 2..]),
        Err(_) => marker.to_string(),
    };
    Some(apply_completion(text, range, &format!("\n{before}{marker}{}", if task { "[ ] " } else { "" })))
}

/// Moves the lines of a list one level in, or `out`. `None` if they aren't all part of a list.
pub fn shift(text: &str, range: Range<usize>, out: bool) -> Option<EditResult> {
    let range = clamp_range(text, range);
    let from = line_start(text, range.start);
    // The start of a line isn't part of what is selected before it.
    let last = if range.end > range.start && text[..range.end].ends_with('\n') { range.end - 1 } else { range.end };
    let end = text[last..].find('\n').map_or(text.len(), |i| last + i);
    if in_code(text, from) {
        return None;
    }
    // Where each line begins, and how many spaces come or go there.
    let (mut new, mut moves, mut at) = (vec![], vec![], from);
    for line in text[from..end].split('\n') {
        let marker = start(line).filter(|s| !s.marker.is_empty() && !s.before.contains('>'))?.marker;
        // As far as the words of the line above, so that numbered lists nest too.
        let there = line.len() - line.trim_start_matches(' ').len();
        let step = if out { marker.len().min(there) } else { marker.len() };
        new.push(if out { line[step..].to_string() } else { " ".repeat(step) + line });
        moves.push((at, step));
        at += line.len() + 1;
    }
    let moved = |place: usize| {
        let before = moves.iter().filter(|(at, _)| *at <= place);
        before.fold(place, |new, (at, step)| if out { new - step.min(&(place - at)) } else { new + step })
    };
    let selection = moved(range.start)..moved(range.end);
    let text = format!("{}{}{}", &text[..from], new.join("\n"), &text[end..]);
    Some(EditResult { text, selection })
}

/// Cells copied from a spreadsheet, as a table.
fn cells(clip: &str) -> Option<String> {
    let clip = clip.trim_end_matches(['\n', '\r']);
    let rows: Vec<Vec<&str>> = clip.lines().map(|line| line.split('\t').collect()).collect();
    let columns = rows.first()?.len();
    // Code that is indented with tabs starts with an empty cell.
    if rows.len() < 2 || columns < 2 || rows.iter().any(|r| r.len() != columns) || rows.iter().all(|r| r[0].is_empty())
    {
        return None;
    }
    let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        out += &line(row.iter().map(|cell| cell.trim().replace('|', "\\|")).collect());
        if i == 0 {
            out += &line(vec!["---".into(); columns]);
        }
    }
    Some(out)
}

fn is_link(text: &str) -> bool {
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty()) && !text.contains(char::is_whitespace)
}

/// What pasting makes of a text, if it is more than the text.
pub fn paste(text: &str, range: Range<usize>, clip: &str) -> Option<EditResult> {
    let range = clamp_range(text, range);
    if in_code(text, line_start(text, range.start)) {
        return None;
    }
    let (selected, link) = (&text[range.clone()], clip.trim());
    if is_link(link) {
        let words = !selected.trim().is_empty() && !selected.contains('\n') && !is_link(selected.trim());
        // In the brackets of a link the address stays an address.
        let fresh = !text[..range.start].ends_with("](");
        return (words && fresh).then(|| apply_completion(text, range.clone(), &format!("[{selected}]({link})")));
    }
    let table = cells(clip)?;
    // A table needs an empty line before it.
    let before = &text[..range.start];
    let gap = match before {
        "" => "",
        _ if before.ends_with("\n\n") => "",
        _ if before.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    Some(apply_completion(text, range, &format!("{gap}{table}")))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn enter(text: &str) -> Option<String> {
        next_line(text, text.len()..text.len()).map(|r| r.text)
    }

    #[test]
    fn return_goes_on_with_a_list() {
        assert_eq!(enter("- a").unwrap(), "- a\n- ");
        assert_eq!(enter("  * a").unwrap(), "  * a\n  * ");
        assert_eq!(enter("9. a").unwrap(), "9. a\n10. ");
        assert_eq!(enter("1) a").unwrap(), "1) a\n2) ");
        assert_eq!(enter("- [x] a").unwrap(), "- [x] a\n- [ ] ");
        assert_eq!(enter("> a").unwrap(), "> a\n> ");
        assert_eq!(enter("> - a").unwrap(), "> - a\n> - ");
        for plain in ["a", "-a", "2026 was", "", "    a", "```\n- a"] {
            assert_eq!(enter(plain), None, "{plain}");
        }
    }

    #[test]
    fn return_in_an_empty_line_ends_the_list() {
        assert_eq!(enter("- a\n- ").unwrap(), "- a\n");
        assert_eq!(enter("- a\n- [ ] ").unwrap(), "- a\n");
        assert_eq!(enter("> a\n> ").unwrap(), "> a\n");
        let split = next_line("- ab", 3..3).unwrap();
        assert_eq!((&*split.text, split.selection), ("- a\n- b", 6..6));
        assert_eq!(next_line("- ab", 0..0), None);
    }

    #[test]
    fn levels_move_in_and_out() {
        let one = shift("- a\n- b", 7..7, false).unwrap();
        assert_eq!((&*one.text, one.selection.clone()), ("- a\n  - b", 9..9));
        let back = shift(&one.text, one.selection, true).unwrap();
        assert_eq!((&*back.text, back.selection), ("- a\n- b", 7..7));
        let both = shift("1. a\n2. b\nc", 0..9, false).unwrap();
        assert_eq!((&*both.text, both.selection.clone()), ("   1. a\n   2. b\nc", 3..15));
        let back = shift(&both.text, both.selection, true).unwrap();
        assert_eq!((&*back.text, back.selection), ("1. a\n2. b\nc", 0..9));
        assert_eq!(shift("- a", 3..3, true).unwrap().text, "- a");
        assert_eq!(shift("- a\nb", 0..5, false), None);
        assert_eq!(shift("a", 1..1, false), None);
    }

    #[test]
    fn a_link_goes_behind_the_selected_words() {
        let link = "https://example.com/a";
        let result = paste("see the docs now", 8..12, link).unwrap();
        assert_eq!((&*result.text, result.selection), ("see the [docs](https://example.com/a) now", 37..37));
        assert_eq!(paste("see ", 4..4, link), None);
        assert_eq!(paste("[a](url)", 4..7, link), None);
        assert_eq!(paste("https://b.c", 0..11, link), None);
        assert_eq!(paste("docs", 0..4, "https://a.b two"), None);
    }

    #[test]
    fn cells_become_a_table() {
        let result = paste("Look:", 5..5, "a\tb|c\r\n1\t\r\n").unwrap();
        assert_eq!(result.text, "Look:\n\n| a | b\\|c |\n| --- | --- |\n| 1 |  |\n");
        for plain in ["a\tb", "a\tb\nc", "\tlet a;\n\tlet b;", "a\nb"] {
            assert_eq!(paste("", 0..0, plain), None, "{plain}");
        }
    }
}
