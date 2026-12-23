//! The boxes of a task list, in Markdown and in what GitHub made of it.

use pulldown_cmark::{Event, Options, Parser};

use crate::html::Block;

/// Where the letter between the brackets of each box is, and whether the box is ticked.
fn boxes(source: &str) -> Vec<(usize, bool)> {
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_GFM;
    let events = Parser::new_ext(source, options).into_offset_iter();
    events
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
}
