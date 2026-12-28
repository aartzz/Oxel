//! The boxes of a task list, in Markdown and in what GitHub made of it.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::html::Block;

fn events(source: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_GFM;
    Parser::new_ext(source, options).into_offset_iter()
}

/// Where the letter between the brackets of each box is, and whether the box is ticked.
fn boxes(source: &str) -> Vec<(usize, bool)> {
    events(source)
        .filter_map(|(event, range)| match event {
            Event::TaskListMarker(done) => Some((range.start + source[range].find('[')? + 1, done)),
            _ => None,
        })
        .collect()
}

/// Whether each box in the Markdown is ticked, from top to bottom. Boxes in code and in
/// HTML comments are none.
pub fn ticked(source: &str) -> Vec<bool> {
    boxes(source).into_iter().map(|(_, done)| done).collect()
}

/// The Markdown with one box ticked that wasn't, or the other way round. Nothing else changes.
pub fn toggle_task(source: &str, index: usize) -> Option<String> {
    let (at, done) = *boxes(source).get(index)?;
    let mut out = source.to_string();
    out.replace_range(at..at + 1, if done { " " } else { "x" });
    Some(out)
}

/// What an item says on its first line, without formatting. A link alone gives its address.
pub fn task_text(source: &str, index: usize) -> Option<String> {
    let (mut count, mut text, mut link, mut inside) = (0, String::new(), None, false);
    for (event, _) in events(source) {
        match event {
            Event::TaskListMarker(_) if inside => break,
            Event::TaskListMarker(_) => {
                inside = count == index;
                count += 1;
            }
            _ if !inside => {}
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::Start(Tag::Link { dest_url, .. }) if text.trim().is_empty() => link = Some(dest_url.to_string()),
            Event::End(TagEnd::Link) => {}
            Event::SoftBreak
            | Event::HardBreak
            | Event::Start(Tag::List(_))
            | Event::End(TagEnd::Item | TagEnd::Paragraph) => break,
            _ => {}
        }
    }
    let text = text.trim();
    let alone = |link: &String| *link == text || text.starts_with('#');
    link.filter(alone).or_else(|| (!text.is_empty()).then(|| text.to_string()))
}

/// The items of the list that has both boxes as its own, and which two they are in.
fn siblings(source: &str, from: usize, to: usize) -> Option<(Vec<Range<usize>>, usize, usize)> {
    struct Open {
        items: Vec<Range<usize>>,
        from: Option<usize>,
        to: Option<usize>,
    }
    let (mut lists, mut index) = (Vec::<Open>::new(), 0);
    for (event, range) in events(source) {
        match event {
            Event::Start(Tag::List(_)) => lists.push(Open { items: vec![], from: None, to: None }),
            Event::Start(Tag::Item) => lists.last_mut()?.items.push(range),
            Event::TaskListMarker(_) => {
                let list = lists.last_mut()?;
                let item = list.items.len().checked_sub(1)?;
                if index == from {
                    list.from = Some(item);
                }
                if index == to {
                    list.to = Some(item);
                }
                index += 1;
            }
            Event::End(TagEnd::List(_)) => {
                let list = lists.pop()?;
                match (list.from, list.to) {
                    (Some(a), Some(b)) => return Some((list.items, a, b)),
                    (None, None) => {}
                    _ => return None,
                }
            }
            _ => {}
        }
    }
    None
}

/// The Markdown with an item, and all that is in it, at the place of another one of the same list.
/// Numbers stay where they are. `None` if that can't be done without changing anything else.
pub fn move_task(source: &str, from: usize, to: usize) -> Option<String> {
    let (items, a, b) = siblings(source, from, to)?;
    if a == b {
        return None;
    }
    let newline = if source.contains("\r\n") { "\r\n" } else { "\n" };
    // Whole lines, each item up to where the next one starts.
    let line_of = |at: usize| source[..at].rfind('\n').map_or(0, |i| i + 1);
    let starts: Vec<usize> = items.iter().map(|item| line_of(item.start)).collect();
    let content = source[..items.last()?.end].trim_end_matches(['\n', '\r', ' ', '\t', '>']).len();
    let end = source[content..].find('\n').map_or(source.len(), |i| content + i + 1);
    // Something else on the line, such as the marker of a list around this one.
    if !items.iter().zip(&starts).all(|(item, start)| source[*start..item.start].chars().all(|c| " \t>".contains(c))) {
        return None;
    }
    let mut parts: Vec<String> = (0..items.len())
        .map(|i| source.get(starts[i]..starts.get(i + 1).copied().unwrap_or(end)).map(str::to_string))
        .collect::<Option<_>>()?;
    let place = |i: usize| items[i].start - starts[i];
    let markers: Vec<(usize, String)> = (0..items.len())
        .map(|i| {
            let at = place(i);
            let marker = parts[i].get(at..)?.split([' ', '\t', '\r', '\n']).next().unwrap_or_default().to_string();
            Some((at, marker))
        })
        .collect::<Option<_>>()?;
    let unfinished = !parts.last()?.ends_with('\n');
    if unfinished {
        parts.last_mut()?.push_str(newline);
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    let moved = order.remove(a);
    order.insert(b, moved);
    let mut out = source[..starts[0]].to_string();
    for (place, old) in order.into_iter().enumerate() {
        let (at, ref marker) = markers[old];
        // Another length would change which lines belong to the item.
        if marker.len() != markers[place].1.len() {
            return None;
        }
        out.push_str(parts[old].get(..at)?);
        out.push_str(&markers[place].1);
        out.push_str(parts[old].get(at + marker.len()..)?);
    }
    if unfinished {
        out.truncate(out.trim_end_matches(['\n', '\r']).len());
    }
    out.push_str(&source[end..]);
    // Markdown has more corners than this knows. All boxes have to be there afterwards.
    (ticked(&out).len() == ticked(source).len()).then_some(out)
}

/// Whether each box that is drawn is ticked, in the order of [`ticked`].
pub fn drawn(blocks: &[Block]) -> Vec<bool> {
    let mut all = vec![];
    collect(blocks, &mut all);
    all
}

fn collect(blocks: &[Block], all: &mut Vec<bool>) {
    for block in blocks {
        match block {
            Block::List { items, .. } => {
                for item in items {
                    all.extend(item.task);
                    collect(&item.blocks, all);
                }
            }
            Block::Quote(blocks) | Block::Alert { blocks, .. } | Block::Details { blocks, .. } => collect(blocks, all),
            Block::Table { rows } => rows.iter().flatten().for_each(|cell| collect(&cell.blocks, all)),
            _ => {}
        }
    }
}

/// Changes one box in blocks that are drawn already, until GitHub sends its own.
pub fn toggle_drawn(blocks: &mut [Block], index: usize) {
    toggle_nth(blocks, &mut { index });
}

/// Returns whether it was in there. `left` counts down to it.
fn toggle_nth(blocks: &mut [Block], left: &mut usize) -> bool {
    blocks.iter_mut().any(|block| match block {
        Block::List { items, .. } => items.iter_mut().any(|item| {
            if let Some(done) = &mut item.task {
                if *left == 0 {
                    *done = !*done;
                    return true;
                }
                *left -= 1;
            }
            toggle_nth(&mut item.blocks, left)
        }),
        Block::Quote(blocks) | Block::Alert { blocks, .. } | Block::Details { blocks, .. } => toggle_nth(blocks, left),
        Block::Table { rows } => rows.iter_mut().flatten().any(|cell| toggle_nth(&mut cell.blocks, left)),
        _ => false,
    })
}

/// Moves an item in blocks that are drawn already, as [`move_task`] does in the Markdown.
pub fn move_drawn(blocks: &mut [Block], from: usize, to: usize) {
    move_nth(blocks, &mut 0, from, to);
}

fn move_nth(blocks: &mut [Block], next: &mut usize, from: usize, to: usize) -> bool {
    blocks.iter_mut().any(|block| match block {
        Block::List { items, .. } => {
            let (mut a, mut b) = (None, None);
            for (i, item) in items.iter_mut().enumerate() {
                if item.task.is_some() {
                    a = a.or((*next == from).then_some(i));
                    b = b.or((*next == to).then_some(i));
                    *next += 1;
                }
                if move_nth(&mut item.blocks, next, from, to) {
                    return true;
                }
            }
            let (Some(a), Some(b)) = (a, b) else { return false };
            let item = items.remove(a);
            items.insert(b, item);
            true
        }
        Block::Quote(blocks) | Block::Alert { blocks, .. } | Block::Details { blocks, .. } => {
            move_nth(blocks, next, from, to)
        }
        Block::Table { rows } => rows.iter_mut().flatten().any(|cell| move_nth(&mut cell.blocks, next, from, to)),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Toggles every box in turn, and checks that only its own letter changed.
    fn check(source: &str, expected: &[bool]) {
        assert_eq!(ticked(source), expected, "{source:?}");
        for (i, done) in expected.iter().enumerate() {
            let out = toggle_task(source, i).unwrap();
            let changed: Vec<_> = source.bytes().zip(out.bytes()).filter(|(a, b)| a != b).collect();
            assert_eq!(out.len(), source.len());
            assert_eq!(changed.len(), 1, "{source:?}");
            assert_eq!(changed[0].1, if *done { b' ' } else { b'x' });
            let mut now = expected.to_vec();
            now[i] = !done;
            assert_eq!(ticked(&out), now, "{source:?}");
        }
        assert_eq!(toggle_task(source, expected.len()), None);
    }

    #[test]
    fn every_kind_of_list_has_boxes() {
        check("- [ ] a\n- [x] b\n- [X] c\n", &[false, true, true]);
        check("* [ ] a\n\n+ [x] b\n\n1. [ ] c\n2. [x] d\n\n3) [ ] e", &[false, true, false, true, false]);
        check("- [x] a\n  - [ ] b\n    1. [x] c\n- d\n  - [ ] e\n", &[true, false, true, false]);
        check("> - [ ] a\n> - [x] b\n>\n> > * [ ] c\n", &[false, true, false]);
        check("Before\r\n\r\n- [ ] a\r\n- [x] b\r\n  - [ ] c\r\n", &[false, true, false]);
        check("- [ ] größe 🎉\n- [x] ü\n", &[false, true]);
        check("<details>\n<summary>More</summary>\n\n- [ ] a\n\n</details>\n\n- [x] b\n", &[false, true]);
    }

    #[test]
    fn what_only_looks_like_a_box_is_skipped() {
        check("```\n- [ ] no\n```\n- [ ] yes\n", &[false]);
        check("~~~md\n- [ ] no\n```\n- [ ] no\n~~~\n- [x] yes\n", &[true]);
        check("- [x] yes\n\n  ```\n  - [ ] no\n  ```\n- [ ] yes\n", &[true, false]);
        check("Text\n\n    - [ ] no\n\n- [x] yes\n", &[true]);
        check("<!--\n- [ ] no\n\n- [ ] no\n-->\n\n- [ ] yes\n", &[false]);
        check("[ ] no\n\n`- [ ] no`\n\n- a [ ] no\n- [link](x)\n- \\[ ] no\n", &[]);
    }

    #[test]
    fn drawn_boxes_come_in_the_same_order() {
        let html = "<ul><li><input type=checkbox class=task-list-item-checkbox checked> a<ul><li>\
                    <input type=checkbox class=task-list-item-checkbox> b</li></ul></li></ul>\
                    <blockquote><ol><li><input type=checkbox class=task-list-item-checkbox> c</li></ol></blockquote>";
        let mut blocks = crate::html::parse(html);
        assert_eq!(drawn(&blocks), ticked("- [x] a\n  - [ ] b\n\n> 1. [ ] c"));
        toggle_drawn(&mut blocks, 2);
        assert_eq!(drawn(&blocks), [true, false, true]);
        toggle_drawn(&mut blocks, 0);
        assert_eq!(drawn(&blocks), [false, false, true]);
        toggle_drawn(&mut blocks, 7);
        assert_eq!(drawn(&blocks), [false, false, true]);
    }

    #[test]
    fn items_move_with_all_that_is_in_them() {
        let moved = |source, from, to| move_task(source, from, to);
        let nested = "- [ ] a\n  - [x] b\n\n  more\n- [ ] c\n- d\n";
        assert_eq!(moved(nested, 0, 2).unwrap(), "- [ ] c\n- [ ] a\n  - [x] b\n\n  more\n- d\n");
        assert_eq!(moved(nested, 2, 0).unwrap(), "- [ ] c\n- [ ] a\n  - [x] b\n\n  more\n- d\n");
        assert_eq!(moved("- [ ] a\n- [x] b", 0, 1).unwrap(), "- [x] b\n- [ ] a");
        assert_eq!(moved("1. [ ] a\n2. [x] b\n3. [ ] c\n\nEnd", 2, 0).unwrap(), "1. [ ] c\n2. [ ] a\n3. [x] b\n\nEnd");
        assert_eq!(moved("* [ ] a\r\n* [x] b", 1, 0).unwrap(), "* [x] b\r\n* [ ] a");
        assert_eq!(moved("Hi\n\n> - [ ] a\n> - [x] b\n\nEnd", 0, 1).unwrap(), "Hi\n\n> - [x] b\n> - [ ] a\n\nEnd");
        assert_eq!(moved("- x\n  - [ ] a\n  - [x] b\n- y\n", 0, 1).unwrap(), "- x\n  - [x] b\n  - [ ] a\n- y\n");
    }

    #[test]
    fn items_stay_where_moving_would_change_more() {
        for (source, from, to) in [
            ("- [ ] a\n  - [x] b\n", 0, 1),
            ("- [ ] a\n\nText\n\n- [x] b\n", 0, 1),
            ("- [ ] a\n", 0, 0),
            ("- [ ] a\n", 0, 5),
            ("- - [ ] a\n  - [x] b\n", 0, 1),
            ("9. [ ] a\n10. [x] b\n", 0, 1),
            ("", 0, 1),
        ] {
            assert_eq!(move_task(source, from, to), None, "{source:?}");
        }
        // An empty list item before a task list must not panic when extracting markers.
        assert_eq!(move_task("-\n- [ ] a\n- [x] b\n", 0, 1).as_deref(), Some("-\n- [x] b\n- [ ] a\n"));
    }

    #[test]
    fn drawn_items_move_like_the_source() {
        let item = |text: &str, inner: &str, on: bool| {
            let on = if on { " checked" } else { "" };
            format!("<li><input type=checkbox class=task-list-item-checkbox{on}> {text}{inner}</li>")
        };
        let html = format!(
            "<ul>{}{}</ul>",
            item("a", &format!("<ul>{}</ul>", item("b", "", true)), false),
            item("c", "", false)
        );
        let mut blocks = crate::html::parse(&html);
        move_drawn(&mut blocks, 0, 1);
        assert_eq!(drawn(&blocks), [false, true, false], "they aren't in the same list");
        move_drawn(&mut blocks, 0, 2);
        assert_eq!(drawn(&blocks), ticked(&move_task("- [ ] a\n  - [x] b\n- [ ] c\n", 0, 2).unwrap()));
    }

    #[test]
    fn an_item_says_its_first_line_without_formatting() {
        let source = "- [ ] Check **all** `valves`\n  and more\n  - [x] Inner\n- [ ] #12\n- [ ] [#7](https://github.com/a/b/issues/7)\n";
        let text = |index| task_text(source, index);
        assert_eq!(text(0).as_deref(), Some("Check all valves"));
        assert_eq!(text(1).as_deref(), Some("Inner"));
        assert_eq!(text(2).as_deref(), Some("#12"));
        assert_eq!(text(3).as_deref(), Some("https://github.com/a/b/issues/7"));
        assert_eq!(text(4), None);
    }
}
