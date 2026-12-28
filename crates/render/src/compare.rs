//! Compares two versions of rendered documents, tables, notebooks, and diffs.

use std::{
    collections::HashMap,
    collections::hash_map::DefaultHasher,
    fmt::{self, Write},
    hash::Hasher,
};

use similar::{Algorithm, DiffTag, capture_diff_slices};

use crate::{
    diff::{self, RowKind},
    files::{csv, notebook},
    html,
};

/// Unchanged rows kept around a change in a table.
const AROUND: usize = 3;
/// Maximum number of rows compared or returned for a table.
const MAX_TABLE_ROWS: usize = 2_000;
/// Shortest run of rows that counts as moved.
const MIN_MOVED_ROWS: usize = 3;
/// Fewest letters or digits a moved run must contain in all.
const MIN_MOVED_CHARS: usize = 20;
/// Above this many changed rows, move detection gives up.
const MAX_CHANGED_ROWS: usize = 20_000;
/// Maximum places to match for any one line of text.
const MAX_MATCHES_PER_TEXT: usize = 50;

/// How an item in a comparison relates to the two versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Same,
    Added,
    Removed,
}

/// One row in a table comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub mark: Mark,
    pub cells: Vec<(Mark, String)>,
    pub line: usize,
    /// True when unchanged rows were left out right before this row.
    pub gap: bool,
}

/// Hashes formatted text without allocating a string.
struct HashWriter(DefaultHasher);

impl Write for HashWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.write(text.as_bytes());
        Ok(())
    }
}

fn debug_hash<T: fmt::Debug>(value: &T) -> u64 {
    let mut writer = HashWriter(DefaultHasher::new());
    let _ = write!(&mut writer, "{value:?}");
    writer.0.finish()
}

/// Maps each item to the index of the first equal item, using a hash of its Debug text.
fn intern<'a, T: PartialEq + fmt::Debug>(old: &'a [T], new: &'a [T]) -> (Vec<usize>, Vec<usize>) {
    let mut unique: Vec<&'a T> = Vec::new();
    let mut buckets: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut id = |item: &'a T| {
        let bucket = buckets.entry(debug_hash(item)).or_default();
        if let Some(&found) = bucket.iter().find(|&&index| unique[index] == item) {
            return found;
        }
        let next = unique.len();
        unique.push(item);
        bucket.push(next);
        next
    };
    (old.iter().map(&mut id).collect(), new.iter().map(&mut id).collect())
}

/// Compares two lists of the same kind item by item, giving one list block per run of the same mark.
fn diff_lists(
    old_start: Option<u32>,
    old_items: &[html::ListItem],
    new_start: Option<u32>,
    new_items: &[html::ListItem],
    out: &mut Vec<(Mark, html::Block)>,
) {
    let (old_ids, new_ids) = intern(old_items, new_items);
    let mut push_run = |mark: Mark, start: Option<u32>, items: &[html::ListItem]| {
        if items.is_empty() {
            return;
        }
        if let Some((last_mark, html::Block::List { items: last_items, .. })) = out.last_mut()
            && *last_mark == mark
        {
            last_items.extend_from_slice(items);
        } else {
            out.push((mark, html::Block::List { start, items: items.to_vec() }));
        }
    };
    for op in capture_diff_slices(Algorithm::Myers, &old_ids, &new_ids) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        let old_run_start = old_start.map(|base| base.saturating_add(old_range.start as u32));
        let new_run_start = new_start.map(|base| base.saturating_add(new_range.start as u32));
        match tag {
            DiffTag::Equal => push_run(Mark::Same, new_run_start, &new_items[new_range]),
            DiffTag::Delete => push_run(Mark::Removed, old_run_start, &old_items[old_range]),
            DiffTag::Insert => push_run(Mark::Added, new_run_start, &new_items[new_range]),
            DiffTag::Replace => {
                push_run(Mark::Removed, old_run_start, &old_items[old_range]);
                push_run(Mark::Added, new_run_start, &new_items[new_range]);
            }
        }
    }
}

/// The rendered blocks of two versions of a document in reading order, removed ones before added ones.
pub fn blocks(old: &[html::Block], new: &[html::Block]) -> Vec<(Mark, html::Block)> {
    let (old_ids, new_ids) = intern(old, new);
    let mut out = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &old_ids, &new_ids) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                out.extend(new[new_range].iter().cloned().map(|block| (Mark::Same, block)));
            }
            DiffTag::Delete => {
                out.extend(old[old_range].iter().cloned().map(|block| (Mark::Removed, block)));
            }
            DiffTag::Insert => {
                out.extend(new[new_range].iter().cloned().map(|block| (Mark::Added, block)));
            }
            DiffTag::Replace => {
                if old_range.len() == 1
                    && new_range.len() == 1
                    && let (
                        html::Block::List { start: old_start, items: old_items },
                        html::Block::List { start: new_start, items: new_items },
                    ) = (&old[old_range.start], &new[new_range.start])
                    && old_start.is_some() == new_start.is_some()
                {
                    diff_lists(*old_start, old_items, *new_start, new_items, &mut out);
                } else {
                    out.extend(old[old_range].iter().cloned().map(|block| (Mark::Removed, block)));
                    out.extend(new[new_range].iter().cloned().map(|block| (Mark::Added, block)));
                }
            }
        }
    }
    out
}

/// Plain rows extracted from a table, with the header as row 0 when present.
struct TableRow {
    line: usize,
    cells: Vec<String>,
}

fn table_rows(table: &csv::Table, columns: usize) -> Vec<TableRow> {
    if table.is_empty() {
        return Vec::new();
    }
    let data_count = table.len().min(MAX_TABLE_ROWS.saturating_sub(1));
    let mut rows = Vec::with_capacity(data_count + 1);
    let head = (0..columns).map(|column| table.head(column).to_string()).collect();
    rows.push(TableRow { line: 1, cells: head });
    for row in 0..data_count {
        let cells = (0..columns).map(|column| table.cell(row, column).to_string()).collect();
        rows.push(TableRow { line: table.line(row), cells });
    }
    rows
}

fn shares_half(old: &[String], new: &[String]) -> bool {
    let total = old.len();
    if total == 0 || new.len() != total {
        return false;
    }
    let same = old.iter().zip(new).filter(|(left, right)| left == right).count();
    same * 2 >= total
}

fn plain_row(mark: Mark, row: &TableRow) -> Row {
    let cells = row.cells.iter().cloned().map(|cell| (mark, cell)).collect();
    Row { mark, cells, line: row.line, gap: false }
}

fn paired_row(mark: Mark, row: &TableRow, other: &TableRow) -> Row {
    let cells = row
        .cells
        .iter()
        .zip(&other.cells)
        .map(|(cell, peer)| (if cell == peer { Mark::Same } else { mark }, cell.clone()))
        .collect();
    Row { mark, cells, line: row.line, gap: false }
}

/// Rows of two tables compared, keeping unchanged rows only within 3 rows of a change.
pub fn tables(old: &csv::Table, new: &csv::Table) -> Vec<Row> {
    let columns = old.columns().max(new.columns());
    let old_rows = table_rows(old, columns);
    let new_rows = table_rows(new, columns);
    let old_cells: Vec<&[String]> = old_rows.iter().map(|row| row.cells.as_slice()).collect();
    let new_cells: Vec<&[String]> = new_rows.iter().map(|row| row.cells.as_slice()).collect();

    let mut all = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &old_cells, &new_cells) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                all.extend(new_rows[new_range].iter().map(|row| plain_row(Mark::Same, row)));
            }
            DiffTag::Delete => {
                all.extend(old_rows[old_range].iter().map(|row| plain_row(Mark::Removed, row)));
            }
            DiffTag::Insert => {
                all.extend(new_rows[new_range].iter().map(|row| plain_row(Mark::Added, row)));
            }
            DiffTag::Replace => {
                let paired = old_range.len().min(new_range.len());
                for offset in 0..old_range.len() {
                    let old_row = &old_rows[old_range.start + offset];
                    if offset < paired {
                        let new_row = &new_rows[new_range.start + offset];
                        if shares_half(&old_row.cells, &new_row.cells) {
                            all.push(paired_row(Mark::Removed, old_row, new_row));
                            continue;
                        }
                    }
                    all.push(plain_row(Mark::Removed, old_row));
                }
                for offset in 0..new_range.len() {
                    let new_row = &new_rows[new_range.start + offset];
                    if offset < paired {
                        let old_row = &old_rows[old_range.start + offset];
                        if shares_half(&old_row.cells, &new_row.cells) {
                            all.push(paired_row(Mark::Added, new_row, old_row));
                            continue;
                        }
                    }
                    all.push(plain_row(Mark::Added, new_row));
                }
            }
        }
    }

    let mut near = vec![false; all.len()];
    for index in (0..all.len()).filter(|&index| all[index].mark != Mark::Same) {
        near[index.saturating_sub(AROUND)..(index + AROUND + 1).min(all.len())].fill(true);
    }

    let mut out = Vec::new();
    let mut expected = 0usize;
    for (index, mut row) in all.into_iter().enumerate() {
        if !near[index] {
            continue;
        }
        row.gap = index > expected;
        expected = index + 1;
        out.push(row);
        if out.len() == MAX_TABLE_ROWS {
            break;
        }
    }
    out
}

/// The parts of two notebooks in reading order, removed ones before added ones.
pub fn cells(old: &notebook::Notebook, new: &notebook::Notebook) -> Vec<(Mark, notebook::Part)> {
    let (old_ids, new_ids) = intern(&old.parts, &new.parts);
    let mut out = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &old_ids, &new_ids) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                out.extend(new.parts[new_range].iter().cloned().map(|part| (Mark::Same, part)));
            }
            DiffTag::Delete => {
                out.extend(old.parts[old_range].iter().cloned().map(|part| (Mark::Removed, part)));
            }
            DiffTag::Insert => {
                out.extend(new.parts[new_range].iter().cloned().map(|part| (Mark::Added, part)));
            }
            DiffTag::Replace => {
                out.extend(old.parts[old_range].iter().cloned().map(|part| (Mark::Removed, part)));
                out.extend(new.parts[new_range].iter().cloned().map(|part| (Mark::Added, part)));
            }
        }
    }
    out
}

/// Marks removed and added rows that appear as a matching run of at least 3 rows on the other side.
pub fn moved(diff: &diff::FileDiff) -> Vec<bool> {
    let total = diff.rows.len();
    let mut out = vec![false; total];
    let changed = diff.rows.iter().filter(|row| matches!(row.kind, RowKind::Removed | RowKind::Added)).count();
    if changed > MAX_CHANGED_ROWS {
        return out;
    }

    let trimmed = |index: usize| diff.line(index).trim();
    let mut added_places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, row) in diff.rows.iter().enumerate() {
        if row.kind == RowKind::Added {
            let places = added_places.entry(trimmed(index)).or_default();
            if places.len() <= MAX_MATCHES_PER_TEXT {
                places.push(index);
            }
        }
    }

    let is_removed = |index: usize| diff.rows[index].kind == RowKind::Removed;
    let is_added = |index: usize| diff.rows[index].kind == RowKind::Added;
    let mut visited: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();

    for removed in 0..total {
        if !is_removed(removed) {
            continue;
        }
        let Some(places) = added_places.get(trimmed(removed)) else { continue };
        if places.len() > MAX_MATCHES_PER_TEXT {
            continue;
        }
        for &added in places {
            if removed > 0
                && added > 0
                && is_removed(removed - 1)
                && is_added(added - 1)
                && trimmed(removed - 1) == trimmed(added - 1)
                && (out[removed - 1] && out[added - 1]
                    || added_places.get(trimmed(removed - 1)).is_some_and(|prev| prev.len() <= MAX_MATCHES_PER_TEXT))
            {
                continue;
            }
            let mut rem_start = removed;
            let mut add_start = added;
            while rem_start > 0
                && add_start > 0
                && is_removed(rem_start - 1)
                && is_added(add_start - 1)
                && trimmed(rem_start - 1) == trimmed(add_start - 1)
            {
                rem_start -= 1;
                add_start -= 1;
            }
            if !visited.insert((rem_start, add_start)) {
                continue;
            }
            let mut length = removed - rem_start + 1;
            while rem_start + length < total
                && add_start + length < total
                && is_removed(rem_start + length)
                && is_added(add_start + length)
                && trimmed(rem_start + length) == trimmed(add_start + length)
            {
                length += 1;
            }
            if length < MIN_MOVED_ROWS {
                continue;
            }
            let chars: usize = (rem_start..rem_start + length)
                .map(|index| trimmed(index).chars().filter(|ch| ch.is_alphanumeric()).count())
                .sum();
            if chars >= MIN_MOVED_CHARS {
                out[rem_start..rem_start + length].fill(true);
                out[add_start..add_start + length].fill(true);
            }
        }
    }
    out
}

/// The heading text after the second `@@` of a hunk line, or `None` when empty.
pub fn function_name(head: &str) -> Option<&str> {
    let (_, rest) = head.strip_prefix("@@")?.trim_start_matches('@').split_once("@@")?;
    let name = rest.trim_start_matches('@').trim();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(text: &str) -> html::Block {
        html::parse(&format!("<p>{text}</p>")).pop().unwrap()
    }

    fn list_item(text: &str) -> html::ListItem {
        html::ListItem { task: None, anchor: None, blocks: vec![para(text)] }
    }

    #[test]
    fn blocks_put_removed_before_added() {
        let old = html::parse("<p>one</p><p>two</p><p>three</p>");
        let new = html::parse("<p>one</p><p>TWO</p><p>extra</p><p>three</p>");
        assert_eq!(
            blocks(&old, &new),
            vec![
                (Mark::Same, para("one")),
                (Mark::Removed, para("two")),
                (Mark::Added, para("TWO")),
                (Mark::Added, para("extra")),
                (Mark::Same, para("three")),
            ]
        );
    }

    #[test]
    fn blocks_compare_replaced_lists_item_by_item() {
        let old = html::parse("<ul><li>a</li><li>b</li><li>c</li></ul>");
        let new = html::parse("<ul><li>a</li><li>x</li><li>c</li></ul>");
        assert_eq!(
            blocks(&old, &new),
            vec![
                (Mark::Same, html::Block::List { start: None, items: vec![list_item("a")] }),
                (Mark::Removed, html::Block::List { start: None, items: vec![list_item("b")] }),
                (Mark::Added, html::Block::List { start: None, items: vec![list_item("x")] }),
                (Mark::Same, html::Block::List { start: None, items: vec![list_item("c")] }),
            ]
        );
    }

    #[test]
    fn blocks_keep_ordered_list_numbers_and_separate_kinds() {
        let old = html::parse("<ol><li>one</li><li>two</li><li>three</li></ol>");
        let new = html::parse("<ol><li>one</li><li>new</li><li>more</li><li>three</li></ol>");
        assert_eq!(
            blocks(&old, &new),
            vec![
                (Mark::Same, html::Block::List { start: Some(1), items: vec![list_item("one")] }),
                (Mark::Removed, html::Block::List { start: Some(2), items: vec![list_item("two")] }),
                (Mark::Added, html::Block::List { start: Some(2), items: vec![list_item("new"), list_item("more")] },),
                (Mark::Same, html::Block::List { start: Some(4), items: vec![list_item("three")] }),
            ]
        );

        let unordered = html::parse("<ul><li>one</li></ul>");
        let ordered = html::parse("<ol><li>one</li></ol>");
        assert_eq!(
            blocks(&unordered, &ordered),
            vec![(Mark::Removed, unordered[0].clone()), (Mark::Added, ordered[0].clone())]
        );
    }

    #[test]
    fn tables_mark_changed_cells_and_gaps() {
        let old = csv::Table::parse("id,name,role\n1,ada,dev\n2,bob,ops\n", ',');
        let new = csv::Table::parse("id,name,role\n1,ada,lead\n2,bob,ops\n", ',');
        let diff = tables(&old, &new);
        assert_eq!(
            diff,
            vec![
                Row {
                    mark: Mark::Same,
                    cells: vec![(Mark::Same, "id".into()), (Mark::Same, "name".into()), (Mark::Same, "role".into())],
                    line: 1,
                    gap: false,
                },
                Row {
                    mark: Mark::Removed,
                    cells: vec![(Mark::Same, "1".into()), (Mark::Same, "ada".into()), (Mark::Removed, "dev".into())],
                    line: 2,
                    gap: false,
                },
                Row {
                    mark: Mark::Added,
                    cells: vec![(Mark::Same, "1".into()), (Mark::Same, "ada".into()), (Mark::Added, "lead".into())],
                    line: 2,
                    gap: false,
                },
                Row {
                    mark: Mark::Same,
                    cells: vec![(Mark::Same, "2".into()), (Mark::Same, "bob".into()), (Mark::Same, "ops".into())],
                    line: 3,
                    gap: false,
                },
            ]
        );

        let old_diff = csv::Table::parse("a,b,c\n1,2,3\n", ',');
        let new_diff = csv::Table::parse("a,b,c\n1,9,8\n", ',');
        let replaced = tables(&old_diff, &new_diff);
        assert_eq!(
            replaced[1].cells,
            vec![(Mark::Removed, "1".into()), (Mark::Removed, "2".into()), (Mark::Removed, "3".into())]
        );
        assert_eq!(
            replaced[2].cells,
            vec![(Mark::Added, "1".into()), (Mark::Added, "9".into()), (Mark::Added, "8".into())]
        );
    }

    #[test]
    fn tables_trim_far_unchanged_rows_and_cap_length() {
        let mut old_text = String::from("k,v\n");
        let mut new_text = String::from("k,v\n");
        for i in 1..=12 {
            old_text.push_str(&format!("{i},same\n"));
            if i == 10 {
                new_text.push_str("10,changed\n");
            } else {
                new_text.push_str(&format!("{i},same\n"));
            }
        }
        let diff = tables(&csv::Table::parse(&old_text, ','), &csv::Table::parse(&new_text, ','));
        let lines: Vec<(Mark, usize, bool)> = diff.iter().map(|row| (row.mark, row.line, row.gap)).collect();
        assert_eq!(
            lines,
            vec![
                (Mark::Same, 8, true),
                (Mark::Same, 9, false),
                (Mark::Same, 10, false),
                (Mark::Removed, 11, false),
                (Mark::Added, 11, false),
                (Mark::Same, 12, false),
                (Mark::Same, 13, false),
            ]
        );

        let identical = csv::Table::parse(&old_text, ',');
        assert!(tables(&identical, &identical).is_empty());

        let mut big_old = String::from("n\n");
        let mut big_new = String::from("n\n");
        for i in 0..2_500 {
            big_old.push_str(&format!("old_{i}\n"));
            big_new.push_str(&format!("new_{i}\n"));
        }
        let capped = tables(&csv::Table::parse(&big_old, ','), &csv::Table::parse(&big_new, ','));
        assert_eq!(capped.len(), MAX_TABLE_ROWS);
    }

    #[test]
    fn cells_compare_notebook_parts() {
        let old = notebook::Notebook {
            language: "python".into(),
            parts: vec![
                notebook::Part::Markdown("# Title".into()),
                notebook::Part::Code { count: Some(1), text: "x = 1".into() },
                notebook::Part::Output { text: "1".into(), error: false },
            ],
            cut: false,
        };
        let new = notebook::Notebook {
            language: "python".into(),
            parts: vec![
                notebook::Part::Markdown("# Title".into()),
                notebook::Part::Code { count: Some(2), text: "x = 2".into() },
                notebook::Part::Output { text: "2".into(), error: false },
            ],
            cut: false,
        };
        assert_eq!(
            cells(&old, &new),
            vec![
                (Mark::Same, old.parts[0].clone()),
                (Mark::Removed, old.parts[1].clone()),
                (Mark::Removed, old.parts[2].clone()),
                (Mark::Added, new.parts[1].clone()),
                (Mark::Added, new.parts[2].clone()),
            ]
        );
    }

    #[test]
    fn moved_finds_reindented_runs_and_ignores_short_ones() {
        let patch = concat!(
            "@@ -1,6 +1,2 @@\n",
            " top\n",
            "-fn compute_total(values: &[i32]) -> i32 {\n",
            "-    values.iter().sum()\n",
            "-}\n",
            "-only_removed_line();\n",
            " mid\n",
            "@@ -20,2 +16,5 @@\n",
            " before\n",
            "+    fn compute_total(values: &[i32]) -> i32 {\n",
            "+        values.iter().sum()\n",
            "+    }\n",
            " after\n",
        );
        let diff = diff::FileDiff::parse(patch.into());
        let flags = moved(&diff);
        assert_eq!(flags.len(), diff.rows.len());
        let marked: Vec<&str> =
            diff.rows.iter().enumerate().filter(|(i, _)| flags[*i]).map(|(i, _)| diff.line(i).trim()).collect();
        assert_eq!(
            marked,
            vec![
                "fn compute_total(values: &[i32]) -> i32 {",
                "values.iter().sum()",
                "}",
                "fn compute_total(values: &[i32]) -> i32 {",
                "values.iter().sum()",
                "}",
            ]
        );

        let too_short = "@@ -1,3 +1,3 @@\n-alpha_beta_gamma\n-delta_epsilon\n+alpha_beta_gamma\n+delta_epsilon\n";
        assert!(moved(&diff::FileDiff::parse(too_short.into())).into_iter().all(|flag| !flag));

        let too_few_chars = "@@ -1,3 +1,3 @@\n-a = 1\n-b = 2\n-c = 3\n+a = 1\n+b = 2\n+c = 3\n";
        assert!(moved(&diff::FileDiff::parse(too_few_chars.into())).into_iter().all(|flag| !flag));
    }

    #[test]
    fn moved_gives_up_above_the_changed_row_limit() {
        let count = 10_005;
        let mut patch = format!("@@ -1,{count} +1,{count} @@\n");
        for i in 0..count {
            patch.push_str(&format!("-let unique_value_{i} = {i};\n"));
        }
        for i in 0..count {
            patch.push_str(&format!("+let unique_value_{i} = {i};\n"));
        }
        let diff = diff::FileDiff::parse(patch.into());
        assert!(moved(&diff).into_iter().all(|flag| !flag));
    }

    #[test]
    fn moved_skips_lines_with_more_than_fifty_matches() {
        let copies = 60;
        let mut patch = format!("@@ -1,{} +1,{} @@\n", copies * 3, copies * 3);
        for _ in 0..copies {
            patch.push_str(
                "-let repeated_line_one = 12345;\n-let repeated_line_two = 67890;\n-let repeated_line_three = 54321;\n",
            );
        }
        for _ in 0..copies {
            patch.push_str(
                "+let repeated_line_one = 12345;\n+let repeated_line_two = 67890;\n+let repeated_line_three = 54321;\n",
            );
        }
        let diff = diff::FileDiff::parse(patch.into());
        assert!(moved(&diff).into_iter().all(|flag| !flag));
    }

    #[test]
    fn function_name_reads_text_after_second_at_markers() {
        assert_eq!(function_name("@@ -1,3 +1,4 @@ fn main() {"), Some("fn main() {"));
        assert_eq!(function_name("@@ -1,3 +1,4 @@   impl Foo  "), Some("impl Foo"));
        assert_eq!(function_name("@@@ -1,3 -1,3 +1,4 @@@ fn merge()"), Some("fn merge()"));
        assert_eq!(function_name("@@ -1,3 +1,4 @@ @decorator"), Some("@decorator"));
        assert_eq!(function_name("@@ -1,3 +1,4 @@"), None);
        assert_eq!(function_name("@@ -1,3 +1,4 @@   "), None);
        assert_eq!(function_name("plain line"), None);
    }
}
