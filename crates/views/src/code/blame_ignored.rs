//! Skipping commits listed in `.git-blame-ignore-revs` by mapping lines to their parent revision.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use github::code::BlameRange;
use similar::{DiffOp, TextDiff};

use super::{blame::BlameBlock, short_sha};

/// Maximum number of ignored commits resolved per file.
pub const MAX_IGNORED: usize = 5;

const PATIENCE: Duration = Duration::from_millis(100);

/// Reads full 40-digit commit ids from a `.git-blame-ignore-revs` file, skipping `#` comments and blank lines.
pub fn parse_ignore_revs(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                Some(trimmed.to_ascii_lowercase())
            } else {
                None
            }
        })
        .collect()
}

/// Maps each 0-based line index in `new_text` to the corresponding 0-based line index in `old_text`.
/// Equal lines map one to one, replaced hunks map line by line as far as both sides go, and inserted
/// lines return `None`.
pub fn map_lines(old_text: &str, new_text: &str) -> Vec<Option<usize>> {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    // Two large files with little in common would take seconds.
    let diff = TextDiff::configure().timeout(PATIENCE).diff_slices(&old_lines, &new_lines);
    let mut out = vec![None; new_lines.len()];
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { old_index, new_index, len } => {
                for i in 0..len {
                    out[new_index + i] = Some(old_index + i);
                }
            }
            DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                for i in 0..old_len.min(new_len) {
                    out[new_index + i] = Some(old_index + i);
                }
            }
            DiffOp::Insert { .. } | DiffOp::Delete { .. } => {}
        }
    }
    out
}

/// Parent data needed to skip one ignored commit.
pub struct IgnoredParent {
    pub commit_text: String,
    pub parent_text: String,
    pub parent_ranges: Vec<BlameRange>,
}

/// Result of resolving ignored commits: updated blocks and per-line tooltip notes (1-based line numbers).
pub struct ResolvedBlame {
    pub blocks: Vec<BlameBlock>,
    pub notes: HashMap<usize, String>,
}

fn find_range(ranges: &[BlameRange], line_no: usize) -> Option<&BlameRange> {
    ranges.iter().find(|r| r.starting_line <= line_no && line_no <= r.ending_line)
}

fn push_block(out: &mut Vec<BlameBlock>, range: BlameRange, start: usize, end: usize) {
    if let Some(last) = out.last_mut()
        && last.range.commit.oid == range.commit.oid
        && last.end + 1 == start
    {
        last.end = end;
        last.range.ending_line = end;
        return;
    }
    out.push(BlameBlock { range: BlameRange { starting_line: start, ending_line: end, ..range }, start, end });
}

/// Replaces blocks from ignored commits with attribution from each commit's first parent (one level deep).
/// Lines are first mapped from `shown_text` to the ignored commit's text, then to the parent's text.
pub fn resolve_ignored(
    blocks: &[BlameBlock],
    shown_text: &str,
    parents: &HashMap<String, IgnoredParent>,
) -> ResolvedBlame {
    let mut out = Vec::with_capacity(blocks.len());
    let mut notes = HashMap::new();
    let mut maps: HashMap<&str, Vec<Option<usize>>> = HashMap::new();

    for block in blocks {
        let oid = block.range.commit.oid.as_str();
        let Some(parent) = parents.get(oid) else {
            push_block(&mut out, block.range.clone(), block.start, block.end);
            continue;
        };
        let to_parent = maps.entry(oid).or_insert_with(|| {
            let shown_to_commit = map_lines(&parent.commit_text, shown_text);
            let commit_to_parent = map_lines(&parent.parent_text, &parent.commit_text);
            shown_to_commit.into_iter().map(|c| c.and_then(|j| commit_to_parent.get(j).copied().flatten())).collect()
        });

        for line_no in block.start..=block.end {
            let idx = line_no.saturating_sub(1);
            let mapped = to_parent
                .get(idx)
                .copied()
                .flatten()
                .and_then(|p_idx| find_range(&parent.parent_ranges, p_idx + 1).map(|r| (p_idx + 1, r)));
            match mapped {
                Some((parent_line, parent_range)) => {
                    push_block(&mut out, parent_range.clone(), line_no, line_no);
                    if parent_line != line_no {
                        notes.insert(line_no, format!("Skipped {} (was line {parent_line})", short_sha(oid)));
                    }
                }
                None => {
                    push_block(&mut out, block.range.clone(), line_no, line_no);
                    notes.insert(line_no, format!("From ignored revision {}", short_sha(oid)));
                }
            }
        }
    }

    ResolvedBlame { blocks: out, notes }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::code::BlameCommit;

    use super::*;

    const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const SHA_C: &str = "cccccccccccccccccccccccccccccccccccccccc";

    fn range(start: usize, end: usize, oid: &str) -> BlameRange {
        BlameRange {
            starting_line: start,
            ending_line: end,
            age: 3,
            commit: BlameCommit { oid: oid.into(), ..Default::default() },
        }
    }

    #[test]
    fn reads_ignore_revs_file() {
        let text = format!(
            "# Reformat pass\n\n  {SHA_A}  \n{}\nshortsha\nnot-a-hex-000000000000000000000000000000\n{SHA_B} # inline\n",
            SHA_C.to_uppercase()
        );
        let revs = parse_ignore_revs(&text);
        assert_eq!(revs.len(), 3);
        assert!(revs.contains(SHA_A));
        assert!(revs.contains(SHA_B));
        assert!(revs.contains(SHA_C));
    }

    #[test]
    fn maps_equal_replaced_inserted_and_shifted_lines() {
        // Equal lines map one to one.
        assert_eq!(map_lines("a\nb\nc\n", "a\nb\nc\n"), vec![Some(0), Some(1), Some(2)]);

        // Inserted lines return None and shift following equal lines.
        assert_eq!(map_lines("a\nc\n", "a\nb\nc\n"), vec![Some(0), None, Some(1)]);

        // Replaced hunks map line by line as far as both sides go; extra new lines stay None.
        assert_eq!(map_lines("a\nold1\nd\n", "a\nnew1\nnew2\nd\n"), vec![Some(0), Some(1), None, Some(2)]);

        // Replaced hunk shorter on new side maps each new line to the corresponding old line.
        assert_eq!(map_lines("a\nold1\nold2\nd\n", "a\nnew1\nd\n"), vec![Some(0), Some(1), Some(3)]);
    }

    #[test]
    fn resolves_ignored_commit_across_newer_shown_text() {
        // Parent had 2 lines (both from SHA_A).
        let parent_text = "alpha\nbeta\n";
        // Ignored commit SHA_B reformatted alpha and inserted a new line between them.
        let commit_text = "ALPHA\ninserted\nbeta\n";
        // Newer shown text added a header line at top (from SHA_C), shifting everything down by 1.
        let shown_text = "// header\nALPHA\ninserted\nbeta\n";

        let blocks = vec![
            BlameBlock { range: range(1, 1, SHA_C), start: 1, end: 1 },
            BlameBlock { range: range(2, 4, SHA_B), start: 2, end: 4 },
        ];
        let mut parents = HashMap::new();
        parents.insert(
            SHA_B.into(),
            IgnoredParent {
                commit_text: commit_text.into(),
                parent_text: parent_text.into(),
                parent_ranges: vec![range(1, 2, SHA_A)],
            },
        );

        let resolved = resolve_ignored(&blocks, shown_text, &parents);
        // Line 1: SHA_C (untouched)
        // Line 2 ("ALPHA"): mapped to commit line 1 -> parent line 1 -> SHA_A (moved: 2 != 1)
        // Line 3 ("inserted"): mapped to commit line 2 -> inserted (None) -> stays SHA_B
        // Line 4 ("beta"): mapped to commit line 3 -> parent line 2 -> SHA_A (moved: 4 != 2)
        assert_eq!(resolved.blocks.len(), 4);
        assert_eq!(
            (resolved.blocks[0].start, resolved.blocks[0].end, resolved.blocks[0].range.commit.oid.as_str()),
            (1, 1, SHA_C)
        );
        assert_eq!(
            (resolved.blocks[1].start, resolved.blocks[1].end, resolved.blocks[1].range.commit.oid.as_str()),
            (2, 2, SHA_A)
        );
        assert_eq!(
            (resolved.blocks[2].start, resolved.blocks[2].end, resolved.blocks[2].range.commit.oid.as_str()),
            (3, 3, SHA_B)
        );
        assert_eq!(
            (resolved.blocks[3].start, resolved.blocks[3].end, resolved.blocks[3].range.commit.oid.as_str()),
            (4, 4, SHA_A)
        );

        assert!(!resolved.notes.contains_key(&1));
        assert!(resolved.notes.get(&2).is_some_and(|n| n.contains("was line 1")));
        assert!(resolved.notes.get(&3).is_some_and(|n| n.contains("ignored revision")));
        assert!(resolved.notes.get(&4).is_some_and(|n| n.contains("was line 2")));
    }
}
