//! Parts of a patch: lines, words and halves of a hunk, put into the index or taken from a file.
//!
//! The new content is worked out here, byte by byte, from what is there now. Every line of a chosen hunk has to be
//! where it was drawn, or nothing is written. So what isn't chosen stays exactly as it was, with its line ends.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ffi::OsString,
    ops::Range,
};

use crate::{GitError, Repo, Result, discard::Discarded};

/// Above these, lines are compared by their place only.
const MOST_PAIRED: usize = 1_000_000;
const MOST_COMPARED: usize = 2_500;
const MOST_WORDS: usize = 250_000;

/// What is chosen of a patch. Rows are 0-based lines of its text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    /// Lines, or the header of a hunk for all of it.
    pub rows: HashSet<usize>,
    /// Of changed lines, by the row of the new one: which changes in it, counted from 0 as in `WordPair`.
    pub words: HashMap<usize, HashSet<usize>>,
}

impl Pick {
    pub fn rows(rows: &[usize]) -> Self {
        Self { rows: rows.iter().copied().collect(), words: HashMap::new() }
    }

    pub fn words(added_row: usize, changes: impl IntoIterator<Item = usize>) -> Self {
        Self { rows: HashSet::new(), words: [(added_row, changes.into_iter().collect())].into() }
    }

    fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.words.values().all(HashSet::is_empty)
    }
}

/// A piece of a line that was changed into another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Same(String),
    Changed { old: String, new: String },
}

/// A removed line and the one that took its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordPair {
    pub removed_row: usize,
    pub added_row: usize,
    pub pieces: Vec<Piece>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Same,
    Old,
    New,
}

#[derive(Debug, Clone, Copy)]
struct Line<'a> {
    row: usize,
    sign: Sign,
    /// Without the line feed. A carriage return stays in it.
    text: &'a str,
    feed: bool,
}

#[derive(Debug)]
struct Hunk<'a> {
    row: usize,
    old: Range<usize>,
    new: Range<usize>,
    /// What stands behind the second `@@`.
    about: &'a str,
    lines: Vec<Line<'a>>,
}

#[derive(Debug)]
struct Patch<'a> {
    header: Vec<&'a str>,
    hunks: Vec<Hunk<'a>>,
}

fn whole_only() -> GitError {
    GitError::InvalidInput("this change can only be taken as a whole file".into())
}

pub(crate) fn moved_on() -> GitError {
    GitError::Changed("the file isn't as it was shown any more".into())
}

/// `12,3` as 0-based lines. Without any lines, git names the one before.
fn span(text: &str) -> Option<Range<usize>> {
    let (start, len) = text.split_once(',').unwrap_or((text, "1"));
    let (start, len): (usize, usize) = (start.parse().ok()?, len.parse().ok()?);
    let start = if len == 0 { start } else { start.checked_sub(1)? };
    Some(start..start.checked_add(len)?)
}

impl<'a> Patch<'a> {
    fn parse(text: &'a str) -> Result<Self> {
        // Not `lines()`, which takes the carriage return away too.
        let mut rows = text.strip_suffix('\n').unwrap_or(text).split('\n').enumerate().peekable();
        let mut patch = Self { header: vec![], hunks: vec![] };
        while let Some((row, line)) = rows.next() {
            let Some(rest) = line.strip_prefix("@@ -") else {
                // A second file in it: a link that became a file is one gone and one new.
                if !patch.hunks.is_empty() {
                    return Err(whole_only());
                }
                patch.header.push(line);
                continue;
            };
            let parts = rest.split_once(" +").and_then(|(old, rest)| Some((old, rest.split_once(" @@")?)));
            let hunk = parts.and_then(|(old, (new, about))| Some((span(old)?, span(new)?, about)));
            let (old, new, about) = hunk.ok_or_else(whole_only)?;
            let (mut old_left, mut new_left) = (old.len(), new.len());
            let mut lines: Vec<Line<'a>> = vec![];
            while old_left + new_left > 0 || rows.peek().is_some_and(|(_, l)| l.starts_with('\\')) {
                let (row, line) = rows.next().ok_or_else(whole_only)?;
                if line.starts_with('\\') {
                    lines.last_mut().ok_or_else(whole_only)?.feed = false;
                    continue;
                }
                let (sign, text) = match line.as_bytes().first() {
                    Some(b' ') => (Sign::Same, &line[1..]),
                    Some(b'-') => (Sign::Old, &line[1..]),
                    Some(b'+') => (Sign::New, &line[1..]),
                    // `diff.suppressBlankEmpty`
                    None => (Sign::Same, line),
                    _ => return Err(whole_only()),
                };
                let (from_old, from_new) = (usize::from(sign != Sign::New), usize::from(sign != Sign::Old));
                old_left = old_left.checked_sub(from_old).ok_or_else(whole_only)?;
                new_left = new_left.checked_sub(from_new).ok_or_else(whole_only)?;
                lines.push(Line { row, sign, text, feed: true });
            }
            patch.hunks.push(Hunk { row, old, new, about, lines });
        }
        if patch.header.iter().filter(|l| l.starts_with("diff --")).count() > 1 {
            return Err(whole_only());
        }
        Ok(patch)
    }

    fn is_new(&self) -> bool {
        self.header.contains(&"--- /dev/null")
    }

    fn is_gone(&self) -> bool {
        self.header.contains(&"+++ /dev/null")
    }

    fn mode(&self) -> &'a str {
        let mode = |l: &&'a str| l.strip_prefix("new file mode ").or(l.strip_prefix("deleted file mode "));
        self.header.iter().find_map(mode).unwrap_or("100644")
    }
}

/// Lines next to each other that were removed and added, with those that belong together.
struct Block {
    old: Vec<usize>,
    new: Vec<usize>,
    pairs: Vec<(usize, usize)>,
}

fn blocks(lines: &[Line]) -> Vec<Block> {
    let mut found = vec![];
    let mut at = 0;
    while at < lines.len() {
        if lines[at].sign == Sign::Same {
            at += 1;
            continue;
        }
        let (mut old, mut new) = (vec![], vec![]);
        while let Some(line) = lines.get(at).filter(|l| l.sign != Sign::Same) {
            if line.sign == Sign::Old {
                old.push(at)
            } else {
                new.push(at)
            }
            at += 1;
        }
        let texts = |list: &[usize]| list.iter().map(|i| lines[*i].text).collect::<Vec<_>>();
        let pairs = pairs(&texts(&old), &texts(&new)).into_iter().map(|(o, n)| (old[o], new[n])).collect();
        found.push(Block { old, new, pairs });
    }
    found
}

fn no_spaces(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The longest way to go through both, taking what `worth` something together.
fn align(a: usize, b: usize, worth: impl Fn(usize, usize) -> u32) -> Vec<(usize, usize)> {
    let mut best = vec![0u32; (a + 1) * (b + 1)];
    let at = |i: usize, j: usize| i * (b + 1) + j;
    for i in (0..a).rev() {
        for j in (0..b).rev() {
            let together = match worth(i, j) {
                0 => 0,
                n => n + best[at(i + 1, j + 1)],
            };
            best[at(i, j)] = together.max(best[at(i + 1, j)]).max(best[at(i, j + 1)]);
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, vec![]);
    while i < a && j < b {
        let worth = worth(i, j);
        if worth > 0 && best[at(i, j)] == worth + best[at(i + 1, j + 1)] {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[at(i + 1, j)] >= best[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// Which new line took the place of which old one, in order.
fn pairs(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    if old.len().saturating_mul(new.len()) > MOST_PAIRED {
        return if old.len() == new.len() { (0..old.len()).map(|i| (i, i)).collect() } else { vec![] };
    }
    let (old_bare, new_bare): (Vec<_>, Vec<_>) =
        (old.iter().map(|l| no_spaces(l)).collect(), new.iter().map(|l| no_spaces(l)).collect());
    // First those that only differ in spaces, then what is between them.
    let same = align(old.len(), new.len(), |i, j| u32::from(!old_bare[i].is_empty() && old_bare[i] == new_bare[j]));
    let mut found = vec![];
    let mut from = (0, 0);
    for (o, n) in same.into_iter().chain([(old.len(), new.len())]) {
        let (a, b) = (o - from.0, n - from.1);
        if a == b {
            found.extend((0..a).map(|i| (from.0 + i, from.1 + i)));
        } else if a * b <= MOST_COMPARED {
            let alike = |i: usize, j: usize| alike(old[from.0 + i], new[from.1 + j]);
            found.extend(align(a, b, alike).into_iter().map(|(i, j)| (from.0 + i, from.1 + j)));
        }
        if o < old.len() {
            found.push((o, n));
        }
        from = (o + 1, n + 1);
    }
    found
}

/// How much of two lines is the same, from 0 to 100. Nothing below a half.
fn alike(old: &str, new: &str) -> u32 {
    let mut left: HashMap<&str, usize> = HashMap::new();
    let words = |line| tokens(line).into_iter().filter(|t: &&str| !t.trim().is_empty());
    for word in words(old) {
        *left.entry(word).or_default() += 1;
    }
    let mut both = 0;
    for word in words(new) {
        if let Some(n) = left.get_mut(word).filter(|n| **n > 0) {
            *n -= 1;
            both += word.len();
        }
    }
    let all = no_spaces(old).len() + no_spaces(new).len();
    let share = (200 * both).checked_div(all).unwrap_or(0) as u32;
    if share >= 50 { share } else { 0 }
}

/// Words, spaces between them, and every other character by itself.
fn tokens(line: &str) -> Vec<&str> {
    let kind = |c: char| match c {
        c if c.is_alphanumeric() || c == '_' => 1,
        '\r' => 0,
        c if c.is_whitespace() => 2,
        _ => 0,
    };
    let (mut out, mut start, mut last) = (vec![], 0, 0);
    for (at, c) in line.char_indices() {
        if at > start && (kind(c) == 0 || kind(c) != last) {
            out.push(&line[start..at]);
            start = at;
        }
        last = kind(c);
    }
    if start < line.len() {
        out.push(&line[start..]);
    }
    out
}

fn pieces(old: &str, new: &str) -> Vec<Piece> {
    let (a, b) = (tokens(old), tokens(new));
    let front = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let back = a[front..].iter().rev().zip(b[front..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (&a[front..a.len() - back], &b[front..b.len() - back]);
    let same = match mid_a.len().saturating_mul(mid_b.len()) > MOST_WORDS {
        true => vec![],
        false => align(mid_a.len(), mid_b.len(), |i, j| u32::from(mid_a[i] == mid_b[j])),
    };
    fn keep(out: &mut Vec<Piece>, text: String) {
        match out.last_mut() {
            _ if text.is_empty() => {}
            Some(Piece::Same(before)) => before.push_str(&text),
            _ => out.push(Piece::Same(text)),
        }
    }
    let mut out = vec![];
    keep(&mut out, a[..front].concat());
    let (mut i, mut j) = (0, 0);
    for (o, n) in same.into_iter().chain([(mid_a.len(), mid_b.len())]) {
        if i < o || j < n {
            out.push(Piece::Changed { old: mid_a[i..o].concat(), new: mid_b[j..n].concat() });
        }
        keep(&mut out, mid_a.get(o).map(|t| t.to_string()).unwrap_or_default());
        (i, j) = (o + 1, n + 1);
    }
    keep(&mut out, a[a.len() - back..].concat());
    out
}

/// The line with some of its changes: the new words of the chosen ones, the old words of the others.
pub fn with_words(pieces: &[Piece], chosen: impl Fn(usize) -> bool) -> String {
    let (mut out, mut change) = (String::new(), 0);
    for piece in pieces {
        match piece {
            Piece::Same(text) => out.push_str(text),
            Piece::Changed { old, new } => {
                out.push_str(if chosen(change) { new } else { old });
                change += 1;
            }
        }
    }
    out
}

/// The changed line that `row` belongs to, word by word. `None` if nothing took its place.
pub fn word_pair(patch: &str, row: usize) -> Option<WordPair> {
    let patch = Patch::parse(patch).ok()?;
    let hunk = patch.hunks.iter().find(|h| h.lines.iter().any(|l| l.row == row))?;
    let at = hunk.lines.iter().position(|l| l.row == row)?;
    let (old, new) = blocks(&hunk.lines).into_iter().flat_map(|b| b.pairs).find(|(o, n)| *o == at || *n == at)?;
    let (old, new) = (hunk.lines[old], hunk.lines[new]);
    Some(WordPair { removed_row: old.row, added_row: new.row, pieces: pieces(old.text, new.text) })
}

/// The rows of all lines that replaced another or were replaced, where only a part of the line changed.
pub fn changed_lines(patch: &str) -> Vec<usize> {
    let Ok(patch) = Patch::parse(patch) else { return vec![] };
    let mut rows = vec![];
    for hunk in &patch.hunks {
        for (old, new) in blocks(&hunk.lines).into_iter().flat_map(|b| b.pairs) {
            let (old, new) = (hunk.lines[old], hunk.lines[new]);
            let words = tokens(old.text);
            if old.text != new.text && tokens(new.text).iter().any(|t| !t.trim().is_empty() && words.contains(t)) {
                rows.extend([old.row, new.row]);
            }
        }
    }
    rows
}

/// The rows that change nothing but spaces, line ends and empty lines.
pub fn whitespace_rows(patch: &str) -> Vec<usize> {
    let Ok(patch) = Patch::parse(patch) else { return vec![] };
    let mut rows = vec![];
    for hunk in &patch.hunks {
        for block in blocks(&hunk.lines) {
            let bare = |i: usize| no_spaces(hunk.lines[i].text);
            let mut spaces: Vec<usize> =
                block.pairs.iter().filter(|(o, n)| bare(*o) == bare(*n)).flat_map(|(o, n)| [*o, *n]).collect();
            let rest: Vec<usize> =
                block.old.iter().chain(&block.new).copied().filter(|i| !spaces.contains(i)).collect();
            // An empty line in the middle of new code belongs to that code.
            if rest.iter().all(|i| bare(*i).is_empty()) {
                spaces.extend(rest);
            }
            rows.extend(spaces.into_iter().map(|i| hunk.lines[i].row));
        }
    }
    rows.sort_unstable();
    rows
}

/// The same patch with the hunk at `row` cut wherever unchanged lines are between its changes. `None` if there is
/// nothing to cut.
pub fn split_hunk(patch: &str, row: usize) -> Option<String> {
    let parsed = Patch::parse(patch).ok()?;
    let hunk = parsed.hunks.iter().find(|h| h.row == row)?;
    let mut cuts = vec![];
    let mut last_change = None;
    for (at, _) in hunk.lines.iter().enumerate().filter(|(_, l)| l.sign != Sign::Same) {
        if let Some(last) = last_change
            && at > last + 1
        {
            // At least one unchanged line goes to the next part, to find its place by.
            let between = at - last - 1;
            cuts.push(last + 1 + between / 2);
        }
        last_change = Some(at);
    }
    if cuts.is_empty() {
        return None;
    }
    let rows: Vec<&str> = patch.split_inclusive('\n').collect();
    let mut out = rows[..row].concat();
    let (mut old, mut new, mut from) = (hunk.old.start, hunk.new.start, 0);
    for to in cuts.into_iter().chain([hunk.lines.len()]) {
        let part = &hunk.lines[from..to];
        let count = |without: Sign| part.iter().filter(|l| l.sign != without).count();
        let (olds, news) = (count(Sign::New), count(Sign::Old));
        let start = |at: usize, len: usize| if len == 0 { at } else { at + 1 };
        let about = if from == 0 { hunk.about } else { "" };
        out.push_str(&format!("@@ -{},{olds} +{},{news} @@{about}\n", start(old, olds), start(new, news)));
        let end = hunk
            .lines
            .get(to)
            .map_or_else(|| parsed.hunks.iter().find(|h| h.row > row).map_or(rows.len(), |h| h.row), |l| l.row);
        out.push_str(&rows[part[0].row..end].concat());
        (old, new, from) = (old + olds, new + news, to);
    }
    let rest = parsed.hunks.iter().find(|h| h.row > row).map_or(rows.len(), |h| h.row);
    out.push_str(&rows[rest..].concat());
    Some(out)
}

fn split_lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.split_inclusive(|b| *b == b'\n').collect()
}

/// How a line of the file ends that is the one in the patch. In files on disk, git may have hidden a carriage return.
fn found(there: &[u8], line: &Line, on_disk: bool) -> Option<&'static str> {
    let (text, end) = match there.strip_suffix(b"\n") {
        Some(text) => (text, "\n"),
        None => (there, ""),
    };
    if (end == "\n") != line.feed {
        return None;
    }
    let same = |text: &[u8]| match String::from_utf8_lossy(text) {
        Cow::Borrowed(text) => text == line.text,
        Cow::Owned(text) => text == line.text,
    };
    if same(text) {
        return Some(end);
    }
    match text.strip_suffix(b"\r") {
        Some(text) if on_disk && end == "\n" && same(text) => Some("\r\n"),
        _ => None,
    }
}

/// `base` with the chosen part of the patch. With `reverse`, `base` has the new lines and gets the old ones back.
fn apply(base: &[u8], patch: &Patch, pick: &Pick, reverse: bool, on_disk: bool) -> Result<Vec<u8>> {
    let there = split_lines(base);
    let mut out: Vec<u8> = Vec::with_capacity(base.len());
    let mut put = |text: &[u8]| {
        // The last line had no end, and now there is one after it.
        if out.last().is_some_and(|b| *b != b'\n') && !text.is_empty() {
            out.extend_from_slice(if text.ends_with(b"\r\n") { b"\r\n" } else { b"\n" });
        }
        out.extend_from_slice(text);
    };
    let mut at = 0;
    for hunk in &patch.hunks {
        let all = pick.rows.contains(&hunk.row);
        let words = |row: usize| pick.words.get(&row).filter(|w| !w.is_empty() && !all);
        if !all && !hunk.lines.iter().any(|l| pick.rows.contains(&l.row) || words(l.row).is_some()) {
            continue;
        }
        let place = if reverse { &hunk.new } else { &hunk.old };
        // Without a line to find it by, only the start of the file is certain.
        if place.start < at || place.end > there.len() || (place.is_empty() && place.start != 0) {
            return Err(moved_on());
        }
        there[at..place.start].iter().for_each(|l| put(l));
        at = place.start;

        // Old and new lines in the order of their pairs, so that a chosen line lands where the other one was.
        let mut order: Vec<(usize, Option<usize>)> = vec![];
        let mut blocks = blocks(&hunk.lines).into_iter();
        let mut i = 0;
        while i < hunk.lines.len() {
            if hunk.lines[i].sign == Sign::Same {
                order.push((i, None));
                i += 1;
                continue;
            }
            let Some(block) = blocks.next() else { break };
            let (mut olds, mut news) = (block.old.iter().copied().peekable(), block.new.iter().copied().peekable());
            for (old, new) in block.pairs {
                order.extend(std::iter::from_fn(|| olds.next_if(|o| *o < old)).map(|o| (o, None)));
                order.extend(std::iter::from_fn(|| news.next_if(|n| *n < new)).map(|n| (n, None)));
                olds.next();
                news.next();
                order.push((old, Some(new)));
            }
            order.extend(olds.chain(news).map(|l| (l, None)));
            i += block.old.len() + block.new.len();
        }

        let mut end = "\n";
        let mut next = |line: &Line| -> Result<(&[u8], &'static str)> {
            let text = *there.get(at).ok_or_else(moved_on)?;
            let how = found(text, line, on_disk).ok_or_else(moved_on)?;
            at += 1;
            Ok((text, how))
        };
        let is_base = |sign: Sign| sign == Sign::Same || (sign == Sign::New) == reverse;
        let brought = |line: &Line, end: &str| -> Result<Vec<u8>> {
            if line.text.contains('\u{fffd}') {
                return Err(whole_only());
            }
            let feed = match (line.feed, end) {
                (false, _) => "",
                (true, "\r\n") if !line.text.ends_with('\r') => "\r\n",
                (true, _) => "\n",
            };
            Ok([line.text.as_bytes(), feed.as_bytes()].concat())
        };
        for (first, second) in order {
            let lines: Vec<&Line> = [Some(first), second].into_iter().flatten().map(|i| &hunk.lines[i]).collect();
            if let ([old, new], Some(chosen)) = (&lines[..], second.and_then(|n| words(hunk.lines[n].row))) {
                let (_, how) = next(if reverse { new } else { old })?;
                if old.text.contains('\u{fffd}') || new.text.contains('\u{fffd}') {
                    return Err(whole_only());
                }
                let line = with_words(&pieces(old.text, new.text), |i| chosen.contains(&i) != reverse);
                put(&[line.as_bytes(), how.as_bytes()].concat());
                continue;
            }
            for line in lines {
                let chosen = line.sign != Sign::Same && (all || pick.rows.contains(&line.row));
                if is_base(line.sign) {
                    let (text, how) = next(line)?;
                    if !how.is_empty() {
                        end = how;
                    }
                    if !chosen {
                        put(text);
                    }
                } else if chosen {
                    put(&brought(line, end)?);
                }
            }
        }
    }
    there[at..].iter().for_each(|l| put(l));
    Ok(out)
}

/// What a hunk shows of the file on disk, to be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkText {
    /// Counted from 1.
    pub first_line: usize,
    /// Without carriage returns at the ends of lines, and without the last line feed.
    pub text: String,
}

/// The lines of the hunk at `row` as they are now. `None` if a text field couldn't give them back unchanged.
pub fn hunk_text(patch: &str, row: usize) -> Option<HunkText> {
    let patch = Patch::parse(patch).ok().filter(|p| !p.is_gone())?;
    let hunk = patch.hunks.iter().find(|h| h.row == row)?;
    let lines: Vec<&str> = hunk.lines.iter().filter(|l| l.sign != Sign::Old).map(|l| shown(l.text)).collect();
    let text = lines.join("\n");
    let odd = |c: char| c == char::REPLACEMENT_CHARACTER || c.is_control() && !matches!(c, '\n' | '\t');
    (!lines.is_empty() && !text.contains(odd)).then_some(HunkText { first_line: hunk.new.start + 1, text })
}

fn shown(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

/// `there` with another text. Lines that stay keep their ends, and new ones end like those that they replace.
fn retype(before: Option<&[u8]>, there: &[&[u8]], text: &str) -> Result<Vec<u8>> {
    let end_of = |line: &[u8]| match line {
        [.., b'\r', b'\n'] => "\r\n",
        [.., b'\n'] => "\n",
        _ => "",
    };
    let old = there.iter().map(|line| std::str::from_utf8(line).map(|l| shown(l.strip_suffix('\n').unwrap_or(l))));
    let old: Vec<&str> = old.collect::<std::result::Result<_, _>>().map_err(|_| whole_only())?;
    let new: Vec<&str> = match text {
        "" if old != [""] => vec![],
        _ => text.split('\n').map(shown).collect(),
    };
    if old == new {
        return Err(GitError::InvalidInput("Nothing was changed.".into()));
    }
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (olds, news) = (head..old.len() - tail, head..new.len() - tail);
    let mut same: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    if olds.len().saturating_mul(news.len()) <= MOST_PAIRED {
        let pairs = align(olds.len(), news.len(), |i, j| u32::from(old[head + i] == new[head + j]));
        same.extend(pairs.into_iter().map(|(i, j)| (head + i, head + j)));
    }
    same.extend((0..tail).map(|k| (olds.end + k, news.end + k)));

    let mut end = before.into_iter().chain(there.iter().copied()).map(end_of).find(|e| !e.is_empty()).unwrap_or("\n");
    let mut same = same.into_iter().peekable();
    let (mut at, mut out) = (0, Vec::with_capacity(text.len()));
    for (j, line) in new.iter().enumerate() {
        let next = same.peek().copied();
        let from = match next {
            Some((i, to)) if to == j => {
                same.next();
                at = i;
                Some(i)
            }
            Some((i, _)) => (at < i).then_some(at),
            None => (at < old.len()).then_some(at),
        };
        if let Some(i) = from {
            at = i + 1;
            end = Some(end_of(there[i])).filter(|e| !e.is_empty()).unwrap_or(end);
        }
        // The last line of a file may have none, and that stays so.
        let last = j + 1 == new.len() && there.last().is_some_and(|l| end_of(l).is_empty());
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(if last { "" } else { end }.as_bytes());
    }
    Ok(out)
}

impl Repo {
    /// Writes another text in the place of a hunk of an unstaged `patch`, saving a snapshot first. Refuses if anything
    /// in the file changed since the patch was made.
    pub fn edit_hunk(&self, path: &str, patch: &str, row: usize, text: &str) -> Result<Discarded> {
        let parsed = Patch::parse(patch)?;
        let hunk = parsed.hunks.iter().find(|h| h.row == row).ok_or_else(whole_only)?;
        if hunk_text(patch, row).is_none() {
            return Err(whole_only());
        }
        self.take_snapshot("before editing lines")?;
        let before = self.keep(path)?.ok_or_else(moved_on)?;
        if before.is_link() {
            return Err(whole_only());
        }
        let bytes = self.kept_bytes(&before)?;
        // Git names the content that it compared, as it would be stored.
        let named = parsed.header.iter().find_map(|l| l.strip_prefix("index ")?.split(' ').next()?.split_once(".."));
        let named = named.map(|(_, new)| new).filter(|new| new.len() >= 40).ok_or_else(whole_only)?;
        let path_arg = format!("--path={path}");
        let stored = self.git_write_env(["hash-object", "--stdin", &path_arg], &[], Some(&bytes))?.stdout_string();
        if !stored.starts_with(named) && !before.is(named) {
            return Err(moved_on());
        }
        let there = split_lines(&bytes);
        let lines: Vec<&Line> = hunk.lines.iter().filter(|l| l.sign != Sign::Old).collect();
        let part = there.get(hunk.new.clone()).filter(|part| part.len() == lines.len()).ok_or_else(moved_on)?;
        if !part.iter().zip(&lines).all(|(raw, line)| found(raw, line, true).is_some()) {
            return Err(moved_on());
        }
        let previous = hunk.new.start.checked_sub(1).map(|i| there[i]);
        let content =
            [there[..hunk.new.start].concat(), retype(previous, part, text)?, there[hunk.new.end..].concat()].concat();
        self.write_file(path, &content, None)?;
        Ok(Discarded::one(path, Some(before), self.keep(path)?))
    }

    /// Stages the chosen part of an unstaged `patch`, or takes it out of the index again when `reverse` is set and
    /// the patch is the staged one.
    pub fn stage_pick(&self, path: &str, patch: &str, pick: &Pick, reverse: bool) -> Result<()> {
        self.pick_into_index(path, patch, pick, reverse, &[])
    }

    /// Stages (or unstages when `reverse` is true) selected 0-based line indices from `patch`.
    pub fn stage_lines(&self, path: &str, patch: &str, rows: &[usize], reverse: bool) -> Result<()> {
        self.stage_pick(path, patch, &Pick::rows(rows), reverse)
    }

    pub(crate) fn pick_into_index(
        &self,
        path: &str,
        patch: &str,
        pick: &Pick,
        reverse: bool,
        env: &[(&str, OsString)],
    ) -> Result<()> {
        if pick.is_empty() {
            return Ok(());
        }
        let patch = Patch::parse(patch)?;
        let entry = self.index_entry(path, env)?;
        // The side that the index has now, as the patch sees it.
        let (unknown_before, unknown_after) = match reverse {
            false => (patch.is_new(), patch.is_gone()),
            true => (patch.is_gone(), patch.is_new()),
        };
        let (mode, base) = match &entry {
            Some((mode, oid)) => (mode.as_str(), self.git_read(["cat-file", "blob", oid])?.stdout),
            None if unknown_before => (patch.mode(), vec![]),
            None => return Err(moved_on()),
        };
        // A file that is only marked as to be added is empty there.
        if unknown_before && !base.is_empty() {
            return Err(moved_on());
        }
        let content = apply(&base, &patch, pick, reverse, false)?;
        if unknown_after && content.is_empty() {
            self.git_write_env(["update-index", "--force-remove", "--", path], env, None)?;
            return Ok(());
        }
        let oid = self.git_write_env(["hash-object", "-w", "--stdin"], &[], Some(&content))?.stdout_string();
        let info = format!("{mode},{},{path}", oid.trim());
        self.git_write_env(["update-index", "--add", "--cacheinfo", &info], env, None)?;
        Ok(())
    }

    /// Mode and object of a file in the index. Refuses one in conflict.
    fn index_entry(&self, path: &str, env: &[(&str, OsString)]) -> Result<Option<(String, String)>> {
        let args = ["--literal-pathspecs", "ls-files", "-s", "-z", "--", path];
        let out = self.git_write_env(args, env, None)?.stdout_string();
        let mut found = None;
        for (about, _) in out.split('\0').filter_map(|e| e.split_once('\t')).filter(|(_, name)| *name == path) {
            let mut parts = about.split(' ');
            let (mode, oid, stage) = (parts.next(), parts.next(), parts.next());
            if stage != Some("0") {
                return Err(GitError::InvalidInput("this file has a conflict. Solve it first".into()));
            }
            found = mode.zip(oid).map(|(m, o)| (m.to_owned(), o.to_owned()));
        }
        Ok(found)
    }

    /// Discards the chosen part of an unstaged `patch` from the file, saving a snapshot first.
    pub fn discard_pick(&self, path: &str, patch: &str, pick: &Pick) -> Result<Discarded> {
        if pick.is_empty() {
            return Err(GitError::InvalidInput("choose at least one line".into()));
        }
        let parsed = Patch::parse(patch)?;
        self.take_snapshot("before discarding lines")?;
        let before = self.keep(path)?;
        if before.as_ref().is_some_and(|k| k.is_link()) {
            return Err(whole_only());
        }
        let base = match &before {
            Some(kept) => self.kept_bytes(kept)?,
            None => vec![],
        };
        if before.is_none() != parsed.is_gone() {
            return Err(moved_on());
        }
        let content = apply(&base, &parsed, pick, true, true)?;
        // Checked before anything is written.
        let is_all = |p: &Pick| {
            parsed.hunks.iter().all(|h| {
                p.rows.contains(&h.row) || h.lines.iter().all(|l| l.sign == Sign::Same || p.rows.contains(&l.row))
            })
        };
        if parsed.is_new() && content.is_empty() || parsed.is_gone() && is_all(pick) {
            return self.discard(&[path]);
        }
        self.write_file(path, &content, (parsed.is_gone() && parsed.mode() == "100755").then_some(0o755))?;
        Ok(Discarded::one(path, before, self.keep(path)?))
    }

    /// Discards selected 0-based line indices from an unstaged `patch`, saving a snapshot first.
    pub fn discard_lines(&self, path: &str, patch: &str, rows: &[usize]) -> Result<Discarded> {
        self.discard_pick(path, patch, &Pick::rows(rows))
    }
}
