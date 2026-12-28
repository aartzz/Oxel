//! The same changes shown differently: without those in whitespace, or with more lines around them.
//!
//! Both work on what GitHub sent, so line numbers stay the real ones.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};

use crate::diff::{FileDiff, Row, RowKind};

/// Unchanged lines around a change, as git shows them.
const AROUND: usize = 3;
/// Comparing takes longer only when nearly every line changed. Then the rest counts as changed.
const PATIENCE: Duration = Duration::from_millis(300);

/// Line numbers that GitHub's own diff has, so comments can be on them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    pub old: Vec<Range<u32>>,
    pub new: Vec<Range<u32>>,
}

impl Limits {
    /// The run of lines around a line.
    pub fn around(&self, old_side: bool, line: u32) -> Option<&Range<u32>> {
        let runs = if old_side { &self.old } else { &self.new };
        let at = runs.partition_point(|r| r.end <= line);
        runs.get(at).filter(|r| r.contains(&line))
    }
}

/// Rows that belong together, without their `@@` line.
struct Hunk<'a> {
    /// What stands behind `@@ ... @@`.
    section: &'a str,
    rows: Vec<Row>,
}

fn section(header: &str) -> &str {
    header.trim_start_matches('@').split_once("@@").map_or("", |(_, rest)| rest.trim())
}

fn count(rows: &[Row], number: fn(&Row) -> Option<u32>) -> u32 {
    rows.iter().filter(|r| number(r).is_some()).count() as u32
}

/// Diffs of merges have other rules and stay as they are.
fn is_plain(diff: &FileDiff) -> bool {
    !diff.text.starts_with("@@@")
}

impl FileDiff {
    fn hunks(&self) -> Vec<Hunk<'_>> {
        let mut hunks: Vec<Hunk> = vec![];
        for (i, row) in self.rows.iter().enumerate() {
            match row.kind {
                RowKind::Hunk => hunks.push(Hunk { section: section(self.line(i)), rows: vec![] }),
                _ => hunks.extend(hunks.is_empty().then(|| Hunk { section: "", rows: vec![] })),
            }
            if row.kind != RowKind::Hunk
                && let Some(hunk) = hunks.last_mut()
            {
                hunk.rows.push(row.clone());
            }
        }
        hunks
    }

    /// Puts hunks together again. `text` is what the rows point into.
    fn from_hunks(mut text: String, hunks: Vec<Hunk>) -> Self {
        let mut rows = vec![];
        let (mut additions, mut deletions) = (0, 0);
        // The last lines before the hunk, which its numbers follow from when it has none on one side.
        let (mut old, mut new) = (0, 0);
        for hunk in hunks {
            let first = |number: fn(&Row) -> Option<u32>, last: u32| hunk.rows.iter().find_map(number).unwrap_or(last);
            let (old_start, new_start) = (first(|r| r.old, old), first(|r| r.new, new));
            let (old_count, new_count) = (count(&hunk.rows, |r| r.old), count(&hunk.rows, |r| r.new));
            let start = text.len() as u32;
            text.push_str(&format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@"));
            if !hunk.section.is_empty() {
                text.push(' ');
                text.push_str(hunk.section);
            }
            rows.push(Row { kind: RowKind::Hunk, old: None, new: None, text: start..text.len() as u32 });
            for row in &hunk.rows {
                (old, new) = (row.old.unwrap_or(old), row.new.unwrap_or(new));
                additions += u32::from(row.kind == RowKind::Added);
                deletions += u32::from(row.kind == RowKind::Removed);
            }
            rows.extend(hunk.rows);
        }
        Self { text: text.into(), rows, additions, deletions }
    }

    /// Which lines comments can be on.
    pub fn limits(&self) -> Limits {
        let mut limits = Limits::default();
        for hunk in self.hunks() {
            for (number, out) in
                [((|r| r.old) as fn(&Row) -> Option<u32>, &mut limits.old), (|r| r.new, &mut limits.new)]
            {
                let last = hunk.rows.iter().rev().find_map(number);
                out.extend(
                    hunk.rows.iter().find_map(number).zip(last).map(|(first, last)| first..last.saturating_add(1)),
                );
            }
        }
        limits
    }

    /// Only the lines that were added. The rest of one commit's diff may be missing in the whole one.
    pub fn added_limits(&self) -> Limits {
        let mut new: Vec<Range<u32>> = vec![];
        for line in self.rows.iter().filter(|r| r.kind == RowKind::Added).filter_map(|r| r.new) {
            match new.last_mut() {
                Some(run) if run.end == line => run.end = run.end.saturating_add(1),
                _ => new.push(line..line.saturating_add(1)),
            }
        }
        Limits { old: vec![], new }
    }

    /// Without changes that are only in spaces and tabs, like `git diff -w`. Every changed line is in the
    /// patch, so the whole files aren't needed.
    pub fn without_whitespace(&self) -> Self {
        if !is_plain(self) {
            return self.clone();
        }
        let deadline = Instant::now() + PATIENCE;
        let mut hunks = vec![];
        for hunk in self.hunks() {
            let mut rows: Vec<Row> = vec![];
            let mut at = 0;
            while at < hunk.rows.len() {
                if hunk.rows[at].kind == RowKind::Context {
                    rows.push(hunk.rows[at].clone());
                    at += 1;
                    continue;
                }
                let run = hunk.rows[at..].iter().take_while(|r| r.kind != RowKind::Context).count();
                self.compare_run(&hunk.rows[at..at + run], deadline, &mut rows);
                at += run;
            }
            hunks.extend(trim(hunk.section, rows));
        }
        Self::from_hunks(self.text.to_string(), hunks)
    }

    fn compare_run(&self, run: &[Row], deadline: Instant, out: &mut Vec<Row>) {
        let side = |kind: RowKind| -> Vec<usize> { (0..run.len()).filter(|&i| run[i].kind == kind).collect() };
        let (removed, added) = (side(RowKind::Removed), side(RowKind::Added));
        let bare = |rows: &[usize]| -> Vec<String> {
            let text = |r: &Row| self.text.get(r.text.start as usize..r.text.end as usize).unwrap_or("");
            rows.iter().map(|&i| text(&run[i]).split_whitespace().collect()).collect()
        };
        let push = |out: &mut Vec<Row>, rows: &[usize]| {
            for &i in rows {
                out.push(run[i].clone());
                // "No newline at end of file" belongs to the line above it.
                out.extend(run.get(i + 1).filter(|r| r.kind == RowKind::NoNewline).cloned());
            }
        };
        let ops = capture_diff_slices_deadline(Algorithm::Myers, &bare(&removed), &bare(&added), Some(deadline));
        for op in ops {
            let (tag, old, new) = op.as_tag_tuple();
            if tag == DiffTag::Equal {
                let pairs = removed[old].iter().zip(&added[new]);
                out.extend(pairs.map(|(&o, &n)| Row { kind: RowKind::Context, old: run[o].old, ..run[n].clone() }));
            } else {
                push(out, &removed[old]);
                push(out, &added[new]);
            }
        }
    }

    /// With more lines of the new file, given by number. `None` when `text` isn't the file of this diff.
    pub fn widen(&self, text: &str, shown: &[Range<u32>]) -> Option<Self> {
        if !is_plain(self) {
            return None;
        }
        let mut all = self.text.to_string();
        let base = all.len();
        all.push_str(text);
        u32::try_from(all.len()).ok()?;
        let mut lines: Vec<Range<u32>> = vec![];
        let mut at = base;
        for line in text.split_inclusive('\n') {
            let bare = line.strip_suffix('\n').unwrap_or(line);
            let bare = bare.strip_suffix('\r').unwrap_or(bare);
            lines.push(at as u32..(at + bare.len()) as u32);
            at += line.len();
        }
        let line = |n: u32| lines.get((n as usize).checked_sub(1)?).cloned();
        for (i, row) in self.rows.iter().enumerate() {
            if let Some(new) = row.new {
                let place = line(new)?;
                if all.get(place.start as usize..place.end as usize)? != self.line(i) {
                    return None;
                }
            }
        }

        let mut hunks: Vec<Hunk> = vec![];
        // The next line on both sides, and the line after the last one that shows.
        let (mut old, mut new, mut end) = (1u32, 1u32, None);
        let max_line = (lines.len() as u32).saturating_add(1);
        let fill = |hunks: &mut Vec<Hunk>, end: &mut Option<u32>, old: u32, gap: Range<u32>| {
            let bounded = gap.start..gap.end.min(max_line);
            for n in bounded.clone().filter(|n| shown.iter().any(|s| s.contains(n))) {
                let Some(text) = line(n) else { break };
                if *end != Some(n) {
                    hunks.push(Hunk { section: "", rows: vec![] });
                }
                let row = Row {
                    kind: RowKind::Context,
                    old: Some(old.saturating_add(n - bounded.start)),
                    new: Some(n),
                    text,
                };
                hunks.last_mut().expect("just added").rows.push(row);
                *end = Some(n.saturating_add(1));
            }
        };
        for hunk in self.hunks() {
            let Some(first) = hunk.rows.first() else { continue };
            // A hunk can start with a line that only the old file has.
            let start = first.new.or(first.old.and_then(|o| new.checked_add(o)).map(|s| s.saturating_sub(old)))?;
            fill(&mut hunks, &mut end, old, new..start);
            old = old.checked_add(start.checked_sub(new)?)?;
            new = start.checked_add(count(&hunk.rows, |r| r.new))?;
            old = old.checked_add(count(&hunk.rows, |r| r.old))?;
            match hunks.last_mut().filter(|_| end == Some(start)) {
                Some(before) => {
                    if before.section.is_empty() {
                        before.section = hunk.section;
                    }
                    before.rows.extend(hunk.rows);
                }
                None => hunks.push(hunk),
            }
            end = Some(new);
        }
        fill(&mut hunks, &mut end, old, new..max_line);
        Some(Self::from_hunks(all, hunks))
    }

    /// The lines of the new file that are left out above the hunk in `row`.
    pub fn gap(&self, row: usize) -> Range<u32> {
        if row >= self.rows.len() {
            return 1..1;
        }
        let before = self.rows[..row].iter().rev().find_map(|r| r.new).map_or(1, |n| n.saturating_add(1));
        let after = self.rows[row + 1..].iter().take_while(|r| r.kind != RowKind::Hunk).find_map(|r| r.new);
        before..after.unwrap_or(before).max(before)
    }

    /// Whether the last hunk goes to the end of the file. Git shows fewer lines after a change only there.
    pub fn reaches_end(&self) -> bool {
        let after = self.rows.iter().rev().take_while(|r| r.kind == RowKind::Context).count();
        after < AROUND
    }

    /// Whether no line of the file is left out.
    pub fn is_whole(&self) -> bool {
        let hunks = (0..self.rows.len()).filter(|&i| self.rows[i].kind == RowKind::Hunk);
        self.reaches_end() && hunks.map(|i| self.gap(i)).all(|gap| gap.is_empty())
    }

    /// The first line of the new file below the last hunk.
    pub fn end(&self) -> u32 {
        self.rows.iter().rev().find_map(|r| r.new).map_or(1, |n| n.saturating_add(1))
    }
}

/// Leaves only the lines near a change, in as many hunks as that makes.
fn trim(section: &str, rows: Vec<Row>) -> Vec<Hunk<'_>> {
    let mut near = vec![false; rows.len()];
    for at in (0..rows.len()).filter(|&i| matches!(rows[i].kind, RowKind::Added | RowKind::Removed)) {
        near[at.saturating_sub(AROUND)..(at + AROUND + 1).min(rows.len())].fill(true);
    }
    let mut hunks: Vec<Hunk> = vec![];
    let mut last = None;
    for (i, row) in rows.into_iter().enumerate().filter(|(i, _)| near[*i]) {
        if last.is_none_or(|l: usize| l + 1 != i) {
            hunks.push(Hunk { section: if hunks.is_empty() { section } else { "" }, rows: vec![] });
        }
        hunks.last_mut().expect("just added").rows.push(row);
        last = Some(i);
    }
    hunks
}

#[cfg(test)]
// One run of lines is a list of one range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn shown(diff: &FileDiff) -> Vec<String> {
        let row = |(i, r): (usize, &Row)| {
            let sign = match r.kind {
                RowKind::Hunk => return diff.line(i).to_string(),
                RowKind::NoNewline => "\\",
                RowKind::Added => "+",
                RowKind::Removed => "-",
                RowKind::Context => " ",
            };
            let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
            format!("{}:{} {sign}{}", number(r.old), number(r.new), diff.line(i))
        };
        diff.rows.iter().enumerate().map(row).collect()
    }

    /// Ten lines `l1` to `l10`. The new file has `x` instead of `l5`, and one line more.
    const PATCH: &str = "@@ -4,3 +4,4 @@ fn four()\n l4\n-l5\n+x\n+y\n l6";
    const NEW: &str = "l1\nl2\nl3\nl4\nx\ny\nl6\nl7\nl8\nl9\nl10\n";

    #[test]
    fn more_lines_keep_both_numbers() {
        let diff = FileDiff::parse(PATCH.into());
        assert_eq!((diff.gap(0), diff.end()), (1..4, 8));
        assert!(!diff.is_whole());
        assert!(FileDiff::parse("@@ -1,2 +1,2 @@\n-a\n+b\n c".into()).is_whole());
        assert!(!FileDiff::parse("@@ -1,4 +1,4 @@\n-a\n+b\n c\n d\n e".into()).reaches_end());
        let wide = diff.widen(NEW, &[2..4, 10..12]).unwrap();
        let expected = [
            "@@ -2,5 +2,6 @@ fn four()",
            "2:2  l2",
            "3:3  l3",
            "4:4  l4",
            "5: -l5",
            ":5 +x",
            ":6 +y",
            "6:7  l6",
            "@@ -9,2 +10,2 @@",
            "9:10  l9",
            "10:11  l10",
        ];
        assert_eq!(shown(&wide), expected);
        assert_eq!((wide.additions, wide.deletions), (2, 1));
        assert_eq!((wide.gap(0), wide.gap(8)), (1..2, 8..10));
        // Everything makes one hunk.
        let all = diff.widen(NEW, &[1..100]).unwrap();
        assert_eq!(all.rows.iter().filter(|r| r.kind == RowKind::Hunk).count(), 1);
        assert_eq!(all.rows.len(), 1 + 11 + 1);
        assert!(all.gap(0).is_empty());
    }

    #[test]
    fn another_files_text_is_refused() {
        let diff = FileDiff::parse(PATCH.into());
        assert_eq!(diff.widen("something\nelse\n", &[1..3]), None);
        assert_eq!(diff.widen(&NEW.replace("l6", "l7"), &[1..3]), None);
    }

    #[test]
    fn hunks_that_start_with_a_removed_line() {
        let diff = FileDiff::parse("@@ -1,2 +1 @@\n-a\n b\n@@ -9,2 +8 @@\n-i\n j".into());
        let wide = diff.widen("b\nc\nd\ne\nf\ng\nh\nj\nk\n", &[7..8, 9..10]).unwrap();
        let expected =
            ["@@ -1,2 +1,1 @@", "1: -a", "2:1  b", "@@ -8,4 +7,3 @@", "8:7  h", "9: -i", "10:8  j", "11:9  k"];
        assert_eq!(shown(&wide), expected);
    }

    #[test]
    fn whitespace_changes_go_and_real_ones_stay() {
        let patch = "@@ -1,9 +1,9 @@ fn a()\n-  a\n-  b\n-  c\n-  d\n-  e\n+    a\n+    b\n+    c\n+    d\n+    changed\n f\n g\n h\n i";
        let diff = FileDiff::parse(patch.into()).without_whitespace();
        let expected = [
            "@@ -2,7 +2,7 @@ fn a()",
            "2:2      b",
            "3:3      c",
            "4:4      d",
            "5: -  e",
            ":5 +    changed",
            "6:6  f",
            "7:7  g",
            "8:8  h",
        ];
        assert_eq!(shown(&diff), expected);
        assert_eq!((diff.additions, diff.deletions), (1, 1));
        let only = FileDiff::parse("@@ -1,2 +1,2 @@\n-\ta b\n+  a  b\n c".into()).without_whitespace();
        assert!(only.rows.is_empty());
    }

    #[test]
    fn a_missing_newline_stays_with_its_line() {
        let patch = "@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+c\n\\ No newline at end of file";
        let kinds = |d: &FileDiff| d.rows.iter().map(|r| r.kind).collect::<Vec<_>>();
        let diff = FileDiff::parse(patch.into());
        assert_eq!(kinds(&diff.without_whitespace()), kinds(&diff));
    }

    #[test]
    fn comments_need_lines_that_github_has() {
        let limits = FileDiff::parse(PATCH.into()).limits();
        assert_eq!(limits, Limits { old: vec![4..7], new: vec![4..8] });
        assert_eq!(limits.around(false, 7), Some(&(4..8)));
        assert_eq!((limits.around(false, 8), limits.around(true, 3)), (None, None));
        assert_eq!(FileDiff::parse(PATCH.into()).added_limits().new, [5..7]);
    }

    #[test]
    fn a_very_long_file_stays_quick() {
        let lines = 60_000;
        let mut patch = format!("@@ -1,{lines} +1,{lines} @@\n");
        (0..lines).for_each(|i| patch.push_str(&format!("-  line {i}\n")));
        (0..lines).for_each(|i| patch.push_str(&format!("+    line {i}\n")));
        let start = Instant::now();
        assert!(FileDiff::parse(patch.into()).without_whitespace().rows.is_empty());
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    }
}
