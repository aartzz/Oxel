use std::ops::Range;
use std::sync::Arc;

/// One file's changes. `text` is the patch it was parsed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub text: Arc<str>,
    pub rows: Vec<Row>,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowKind {
    Hunk,
    Context,
    Added,
    Removed,
    /// `\ No newline at end of file`
    NoNewline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// Byte range into `FileDiff::text`, without the +/-/space marker and without the line ending (`\r` stripped).
    pub text: Range<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Added,
    Deleted,
    Modified,
    Renamed,
    Copied,
    ModeChanged,
}

/// A whole `git diff` with file headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHeader {
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub status: Status,
    pub binary: bool,
    pub similarity: Option<u8>,
    pub old_mode: Option<String>,
    pub new_mode: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct HunkHeader {
    old_start: u32,
    old_count: u32,
    new_start: u32,
    new_count: u32,
    prefix_len: usize,
}

fn parse_range_spec(token: &str, prefix: u8) -> Option<(u32, u32)> {
    let bytes = token.as_bytes();
    if bytes.first().copied() != Some(prefix) {
        return None;
    }
    let rest = &token[1..];
    if let Some((start_str, count_str)) = rest.split_once(',') {
        let start = start_str.parse::<u32>().ok()?;
        let count = count_str.parse::<u32>().ok()?;
        Some((start, count))
    } else {
        let start = rest.parse::<u32>().ok()?;
        Some((start, 1))
    }
}

fn parse_hunk_header(line: &str) -> Option<HunkHeader> {
    let bytes = line.as_bytes();
    if bytes.len() < 5 || bytes[0] != b'@' || bytes[1] != b'@' {
        return None;
    }
    let at_count = bytes.iter().take_while(|&&b| b == b'@').count();
    if bytes.get(at_count).copied() != Some(b' ') {
        return None;
    }
    let rest = &line[at_count + 1..];

    // Find closing ` @...` with at least `at_count` `@`s followed by space or end of line.
    let mut close_idx = None;
    let rest_bytes = rest.as_bytes();
    let mut i = 0;
    while i + at_count < rest_bytes.len() {
        if rest_bytes[i] == b' ' {
            let mut j = i + 1;
            while j < rest_bytes.len() && rest_bytes[j] == b'@' {
                j += 1;
            }
            if j - (i + 1) == at_count && (j == rest_bytes.len() || rest_bytes[j] == b' ') {
                close_idx = Some(i);
                break;
            }
        }
        i += 1;
    }
    let close_idx = close_idx?;
    let ranges_str = &rest[..close_idx];

    if at_count == 2 {
        let mut parts = ranges_str.split_ascii_whitespace();
        let old_tok = parts.next()?;
        let new_tok = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let (old_start, old_count) = parse_range_spec(old_tok, b'-')?;
        let (new_start, new_count) = parse_range_spec(new_tok, b'+')?;
        Some(HunkHeader { old_start, old_count, new_start, new_count, prefix_len: 1 })
    } else {
        // Combined diff: e.g. `@@@ -1,3 -1,3 +1,4 @@@`
        let mut old_first: Option<(u32, u32)> = None;
        let mut new_spec: Option<(u32, u32)> = None;
        let mut minus_count = 0usize;
        for tok in ranges_str.split_ascii_whitespace() {
            if tok.starts_with('-') {
                let spec = parse_range_spec(tok, b'-')?;
                if old_first.is_none() {
                    old_first = Some(spec);
                }
                minus_count += 1;
            } else if tok.starts_with('+') {
                new_spec = Some(parse_range_spec(tok, b'+')?);
            } else {
                return None;
            }
        }
        if minus_count == 0 {
            return None;
        }
        let (old_start, old_count) = old_first?;
        let (new_start, new_count) = new_spec?;
        Some(HunkHeader { old_start, old_count, new_start, new_count, prefix_len: at_count - 1 })
    }
}

fn strip_line_ending(raw: &str) -> &str {
    let s = raw.strip_suffix('\n').unwrap_or(raw);
    s.strip_suffix('\r').unwrap_or(s)
}

impl FileDiff {
    /// `patch` is what GitHub's REST API puts in a file's `patch` field: hunks only, no file header.
    pub fn parse(patch: Arc<str>) -> Self {
        let est_rows = (patch.len() / 40).min(1_000_000);
        let mut rows = Vec::with_capacity(est_rows);
        let mut additions: u32 = 0;
        let mut deletions: u32 = 0;

        let mut old_line: u32 = 0;
        let mut new_line: u32 = 0;
        let mut old_rem: u32 = 0;
        let mut new_rem: u32 = 0;
        let mut prefix_len: usize = 1;
        let mut in_hunk = false;

        let mut offset: usize = 0;
        for raw_line in patch.split_inclusive('\n') {
            let line = strip_line_ending(raw_line);
            let start = offset;
            let end = start + line.len();
            offset += raw_line.len();

            if end > u32::MAX as usize {
                break;
            }
            let start_u32 = start as u32;
            let end_u32 = end as u32;

            if !in_hunk {
                if line.starts_with('\\') {
                    rows.push(Row { kind: RowKind::NoNewline, old: None, new: None, text: start_u32..end_u32 });
                } else if let Some(h) = parse_hunk_header(line) {
                    rows.push(Row { kind: RowKind::Hunk, old: None, new: None, text: start_u32..end_u32 });
                    old_line = h.old_start;
                    new_line = h.new_start;
                    old_rem = h.old_count;
                    new_rem = h.new_count;
                    prefix_len = h.prefix_len;
                    in_hunk = old_rem > 0 || new_rem > 0;
                }
                continue;
            }

            if prefix_len == 1 {
                match line.as_bytes().first().copied() {
                    Some(b' ') => {
                        rows.push(Row {
                            kind: RowKind::Context,
                            old: Some(old_line),
                            new: Some(new_line),
                            text: (start_u32 + 1)..end_u32,
                        });
                        old_line = old_line.saturating_add(1);
                        new_line = new_line.saturating_add(1);
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                    Some(b'+') => {
                        rows.push(Row {
                            kind: RowKind::Added,
                            old: None,
                            new: Some(new_line),
                            text: (start_u32 + 1)..end_u32,
                        });
                        new_line = new_line.saturating_add(1);
                        new_rem = new_rem.saturating_sub(1);
                        additions = additions.saturating_add(1);
                    }
                    Some(b'-') => {
                        rows.push(Row {
                            kind: RowKind::Removed,
                            old: Some(old_line),
                            new: None,
                            text: (start_u32 + 1)..end_u32,
                        });
                        old_line = old_line.saturating_add(1);
                        old_rem = old_rem.saturating_sub(1);
                        deletions = deletions.saturating_add(1);
                    }
                    Some(b'\\') => {
                        rows.push(Row { kind: RowKind::NoNewline, old: None, new: None, text: start_u32..end_u32 });
                    }
                    None => {
                        rows.push(Row {
                            kind: RowKind::Context,
                            old: Some(old_line),
                            new: Some(new_line),
                            text: start_u32..start_u32,
                        });
                        old_line = old_line.saturating_add(1);
                        new_line = new_line.saturating_add(1);
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                    Some(_) => {
                        // Content line inside a hunk without a leading marker (e.g. stripped space before `@@`).
                        rows.push(Row {
                            kind: RowKind::Context,
                            old: Some(old_line),
                            new: Some(new_line),
                            text: start_u32..end_u32,
                        });
                        old_line = old_line.saturating_add(1);
                        new_line = new_line.saturating_add(1);
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                }
                in_hunk = old_rem > 0 || new_rem > 0;
            } else {
                // Combined diff mode (`@@@`, etc.)
                if line.starts_with('\\') {
                    rows.push(Row { kind: RowKind::NoNewline, old: None, new: None, text: start_u32..end_u32 });
                } else if line.is_empty() {
                    rows.push(Row {
                        kind: RowKind::Context,
                        old: Some(old_line),
                        new: Some(new_line),
                        text: start_u32..start_u32,
                    });
                    old_line = old_line.saturating_add(1);
                    new_line = new_line.saturating_add(1);
                    old_rem = old_rem.saturating_sub(1);
                    new_rem = new_rem.saturating_sub(1);
                } else {
                    let bytes = line.as_bytes();
                    let p_len = prefix_len.min(bytes.len());
                    let valid_prefix = bytes[..p_len].iter().all(|&b| b == b'+' || b == b'-' || b == b' ');
                    if valid_prefix {
                        let has_plus = bytes[..p_len].contains(&b'+');
                        let has_minus = bytes[..p_len].contains(&b'-');
                        let text_start = start_u32 + p_len as u32;
                        if has_plus {
                            rows.push(Row {
                                kind: RowKind::Added,
                                old: None,
                                new: Some(new_line),
                                text: text_start..end_u32,
                            });
                            new_line = new_line.saturating_add(1);
                            new_rem = new_rem.saturating_sub(1);
                            additions = additions.saturating_add(1);
                        } else if has_minus {
                            rows.push(Row {
                                kind: RowKind::Removed,
                                old: Some(old_line),
                                new: None,
                                text: text_start..end_u32,
                            });
                            old_line = old_line.saturating_add(1);
                            old_rem = old_rem.saturating_sub(1);
                            deletions = deletions.saturating_add(1);
                        } else {
                            rows.push(Row {
                                kind: RowKind::Context,
                                old: Some(old_line),
                                new: Some(new_line),
                                text: text_start..end_u32,
                            });
                            old_line = old_line.saturating_add(1);
                            new_line = new_line.saturating_add(1);
                            old_rem = old_rem.saturating_sub(1);
                            new_rem = new_rem.saturating_sub(1);
                        }
                    } else {
                        rows.push(Row {
                            kind: RowKind::Context,
                            old: Some(old_line),
                            new: Some(new_line),
                            text: start_u32..end_u32,
                        });
                        old_line = old_line.saturating_add(1);
                        new_line = new_line.saturating_add(1);
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                }
                in_hunk = old_rem > 0 || new_rem > 0;
            }
        }

        Self { text: patch, rows, additions, deletions }
    }

    pub fn line(&self, row: usize) -> &str {
        let Some(r) = self.rows.get(row) else {
            return "";
        };
        let start = r.text.start as usize;
        let end = r.text.end as usize;
        self.text.get(start..end).unwrap_or("")
    }

    /// Side by side: pairs of (left row, right row) indexes. A hunk row is on both sides;
    /// removed and added runs are paired up in order.
    pub fn split(&self) -> Vec<(Option<u32>, Option<u32>)> {
        let mut out = Vec::with_capacity(self.rows.len());
        let len = self.rows.len();
        let mut i = 0;

        while i < len {
            match self.rows[i].kind {
                RowKind::Hunk | RowKind::Context | RowKind::NoNewline => {
                    let idx = i as u32;
                    out.push((Some(idx), Some(idx)));
                    i += 1;
                }
                RowKind::Removed => {
                    let rem_start = i;
                    while i < len && self.rows[i].kind == RowKind::Removed {
                        i += 1;
                    }
                    let rem_end = i;

                    let rem_nn = if i < len && self.rows[i].kind == RowKind::NoNewline {
                        let nn = i as u32;
                        i += 1;
                        Some(nn)
                    } else {
                        None
                    };

                    let add_start = i;
                    while i < len && self.rows[i].kind == RowKind::Added {
                        i += 1;
                    }
                    let add_end = i;

                    let add_nn = if add_end > add_start && i < len && self.rows[i].kind == RowKind::NoNewline {
                        let nn = i as u32;
                        i += 1;
                        Some(nn)
                    } else {
                        None
                    };

                    let rem_count = rem_end - rem_start;
                    let add_count = add_end - add_start;
                    let max_count = rem_count.max(add_count);
                    for k in 0..max_count {
                        let left = if k < rem_count { Some((rem_start + k) as u32) } else { None };
                        let right = if k < add_count { Some((add_start + k) as u32) } else { None };
                        out.push((left, right));
                    }
                    if rem_nn.is_some() || add_nn.is_some() {
                        out.push((rem_nn, add_nn));
                    }
                }
                RowKind::Added => {
                    out.push((None, Some(i as u32)));
                    i += 1;
                    if i < len && self.rows[i].kind == RowKind::NoNewline {
                        out.push((None, Some(i as u32)));
                        i += 1;
                    }
                }
            }
        }

        out
    }
}

/// Unquote a git C-style quoted string (starting at the opening `"`), returning `(decoded, rest_after_closing_quote)`.
fn parse_c_quoted(s: &str) -> (String, &str) {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = if bytes.first() == Some(&b'"') { 1 } else { 0 };

    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                break;
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                match bytes[i] {
                    b'\\' => {
                        out.push(b'\\');
                        i += 1;
                    }
                    b'"' => {
                        out.push(b'"');
                        i += 1;
                    }
                    b'a' => {
                        out.push(0x07);
                        i += 1;
                    }
                    b'b' => {
                        out.push(0x08);
                        i += 1;
                    }
                    b'f' => {
                        out.push(0x0c);
                        i += 1;
                    }
                    b'n' => {
                        out.push(b'\n');
                        i += 1;
                    }
                    b'r' => {
                        out.push(b'\r');
                        i += 1;
                    }
                    b't' => {
                        out.push(b'\t');
                        i += 1;
                    }
                    b'v' => {
                        out.push(0x0b);
                        i += 1;
                    }
                    b'0'..=b'7' => {
                        let mut val: u16 = 0;
                        let mut digits = 0;
                        while i < bytes.len() && digits < 3 && (b'0'..=b'7').contains(&bytes[i]) {
                            val = (val << 3) | u16::from(bytes[i] - b'0');
                            i += 1;
                            digits += 1;
                        }
                        out.push((val & 0xff) as u8);
                    }
                    other => {
                        out.push(other);
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }

    let decoded = match String::from_utf8(out) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    let rest = s.get(i..).unwrap_or("");
    (decoded, rest)
}

fn unquote_path(raw: &str) -> String {
    if raw.starts_with('"') { parse_c_quoted(raw).0 } else { raw.to_string() }
}

fn strip_git_prefix(path: String, prefix: &str) -> String {
    if let Some(stripped) = path.strip_prefix(prefix) { stripped.to_string() } else { path }
}

fn parse_header_path(raw: &str, prefix: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches('\r');
    let path = if trimmed.starts_with('"') {
        parse_c_quoted(trimmed).0
    } else {
        // Strip optional `\t<timestamp>` suffix used by some diff tools; git quotes literal tabs.
        let before_tab = trimmed.split('\t').next().unwrap_or(trimmed);
        before_tab.to_string()
    };
    if path == "/dev/null" { None } else { Some(strip_git_prefix(path, prefix)) }
}

fn parse_diff_git_paths(rest: &str) -> (Option<String>, Option<String>) {
    let rest = rest.trim_start();
    if rest.is_empty() {
        return (None, None);
    }

    let (raw_old, raw_new) = if rest.starts_with('"') {
        let (old, after) = parse_c_quoted(rest);
        let after = after.trim_start();
        let new = if after.starts_with('"') { parse_c_quoted(after).0 } else { after.to_string() };
        (old, new)
    } else if let Some(quote_pos) = rest.find(" \"") {
        let old = rest[..quote_pos].to_string();
        let new = parse_c_quoted(&rest[quote_pos + 1..]).0;
        (old, new)
    } else {
        // Both paths unquoted. Check exact midpoint first for identical paths containing spaces.
        let len = rest.len();
        if len % 2 == 1 {
            let mid = len / 2;
            if rest.as_bytes()[mid] == b' ' {
                let left = &rest[..mid];
                let right = &rest[mid + 1..];
                let left_stripped = left.strip_prefix("a/").unwrap_or(left);
                let right_stripped = right.strip_prefix("b/").unwrap_or(right);
                if left_stripped == right_stripped {
                    return (Some(left_stripped.to_string()), Some(right_stripped.to_string()));
                }
            }
        }
        if let Some(pos) = rest.find(" b/") {
            (rest[..pos].to_string(), rest[pos + 1..].to_string())
        } else if let Some(pos) = rest.find(' ') {
            (rest[..pos].to_string(), rest[pos + 1..].to_string())
        } else {
            return (Some(strip_git_prefix(rest.to_string(), "a/")), None);
        }
    };

    let old = if raw_old == "/dev/null" { None } else { Some(strip_git_prefix(raw_old, "a/")) };
    let new = if raw_new == "/dev/null" { None } else { Some(strip_git_prefix(raw_new, "b/")) };
    (old, new)
}

struct PendingFile {
    header: FileHeader,
    hunk_start: Option<usize>,
    hunk_end: usize,
    in_binary_patch: bool,
}

impl PendingFile {
    fn new(old_path: Option<String>, new_path: Option<String>) -> Self {
        Self {
            header: FileHeader {
                old_path,
                new_path,
                status: Status::Modified,
                binary: false,
                similarity: None,
                old_mode: None,
                new_mode: None,
            },
            hunk_start: None,
            hunk_end: 0,
            in_binary_patch: false,
        }
    }

    fn finish(mut self, diff: &str) -> (FileHeader, FileDiff) {
        let patch_slice = match self.hunk_start {
            Some(s) if s <= self.hunk_end && self.hunk_end <= diff.len() => &diff[s..self.hunk_end],
            _ => "",
        };
        let file_diff = FileDiff::parse(Arc::from(patch_slice));
        if self.header.status == Status::Modified
            && !self.header.binary
            && file_diff.rows.is_empty()
            && self.header.old_mode.is_some()
            && self.header.new_mode.is_some()
        {
            self.header.status = Status::ModeChanged;
        }
        (self.header, file_diff)
    }
}

pub fn parse_git(diff: &str) -> Vec<(FileHeader, FileDiff)> {
    let mut results = Vec::new();
    let mut current: Option<PendingFile> = None;

    let mut old_rem: u32 = 0;
    let mut new_rem: u32 = 0;
    let mut prefix_len: usize = 1;
    let mut in_hunk = false;

    let mut offset: usize = 0;
    for raw_line in diff.split_inclusive('\n') {
        let line = strip_line_ending(raw_line);
        let line_start = offset;
        let line_end = offset + raw_line.len();
        offset = line_end;

        if in_hunk {
            if let Some(cur) = current.as_mut() {
                cur.hunk_end = line_end;
            }
            if prefix_len == 1 {
                match line.as_bytes().first().copied() {
                    Some(b' ') | None => {
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                    Some(b'+') => {
                        new_rem = new_rem.saturating_sub(1);
                    }
                    Some(b'-') => {
                        old_rem = old_rem.saturating_sub(1);
                    }
                    Some(b'\\') => {}
                    Some(_) => {
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                }
            } else if !line.starts_with('\\') {
                let bytes = line.as_bytes();
                let p_len = prefix_len.min(bytes.len());
                if !line.is_empty() && bytes[..p_len].iter().all(|&b| b == b'+' || b == b'-' || b == b' ') {
                    let has_plus = bytes[..p_len].contains(&b'+');
                    let has_minus = bytes[..p_len].contains(&b'-');
                    if has_plus {
                        new_rem = new_rem.saturating_sub(1);
                    } else if has_minus {
                        old_rem = old_rem.saturating_sub(1);
                    } else {
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                } else {
                    old_rem = old_rem.saturating_sub(1);
                    new_rem = new_rem.saturating_sub(1);
                }
            }
            in_hunk = old_rem > 0 || new_rem > 0;
            continue;
        }

        // Outside a hunk: check for `\ No newline at end of file` belonging to the just-finished hunk.
        if line.starts_with('\\') {
            if let Some(cur) = current.as_mut()
                && cur.hunk_start.is_some()
                && !cur.in_binary_patch
            {
                cur.hunk_end = line_end;
            }
            continue;
        }

        // New file header: `diff --git ...` (or `diff --cc ...` / `diff --combined ...`)
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(prev) = current.take() {
                results.push(prev.finish(diff));
            }
            let (old_path, new_path) = parse_diff_git_paths(rest);
            current = Some(PendingFile::new(old_path, new_path));
            continue;
        }
        if let Some(rest) = line.strip_prefix("diff --cc ").or_else(|| line.strip_prefix("diff --combined ")) {
            if let Some(prev) = current.take() {
                results.push(prev.finish(diff));
            }
            let path = unquote_path(rest.trim());
            current = Some(PendingFile::new(Some(path.clone()), Some(path)));
            continue;
        }

        let Some(cur) = current.as_mut() else {
            // Plain unified diff without `diff --git` header.
            if let Some(rest) = line.strip_prefix("--- ") {
                let old_path = parse_header_path(rest, "a/");
                let mut pf = PendingFile::new(old_path.clone(), None);
                if old_path.is_none() {
                    pf.header.status = Status::Added;
                }
                current = Some(pf);
            }
            continue;
        };

        if cur.in_binary_patch {
            continue;
        }

        if let Some(h) = parse_hunk_header(line) {
            if cur.hunk_start.is_none() {
                cur.hunk_start = Some(line_start);
            }
            cur.hunk_end = line_end;
            old_rem = h.old_count;
            new_rem = h.new_count;
            prefix_len = h.prefix_len;
            in_hunk = old_rem > 0 || new_rem > 0;
            continue;
        }

        // Only parse header metadata before the first hunk.
        if cur.hunk_start.is_some() {
            continue;
        }

        if let Some(mode) = line.strip_prefix("old mode ") {
            cur.header.old_mode = Some(mode.trim().to_string());
        } else if let Some(mode) = line.strip_prefix("new mode ") {
            cur.header.new_mode = Some(mode.trim().to_string());
        } else if let Some(mode) = line.strip_prefix("new file mode ") {
            cur.header.new_mode = Some(mode.trim().to_string());
            cur.header.status = Status::Added;
            cur.header.old_path = None;
        } else if let Some(mode) = line.strip_prefix("deleted file mode ") {
            cur.header.old_mode = Some(mode.trim().to_string());
            cur.header.status = Status::Deleted;
            cur.header.new_path = None;
        } else if let Some(path) = line.strip_prefix("rename from ") {
            cur.header.old_path = Some(unquote_path(path));
            cur.header.status = Status::Renamed;
        } else if let Some(path) = line.strip_prefix("rename to ") {
            cur.header.new_path = Some(unquote_path(path));
            cur.header.status = Status::Renamed;
        } else if let Some(path) = line.strip_prefix("copy from ") {
            cur.header.old_path = Some(unquote_path(path));
            cur.header.status = Status::Copied;
        } else if let Some(path) = line.strip_prefix("copy to ") {
            cur.header.new_path = Some(unquote_path(path));
            cur.header.status = Status::Copied;
        } else if let Some(rest) = line.strip_prefix("similarity index ") {
            if let Some(num) = rest.trim().strip_suffix('%') {
                cur.header.similarity = num.parse::<u8>().ok();
            }
        } else if line.starts_with("Binary files ") && line.ends_with(" differ") {
            cur.header.binary = true;
        } else if line == "GIT binary patch" {
            cur.header.binary = true;
            cur.in_binary_patch = true;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            let p = parse_header_path(rest, "a/");
            if p.is_none() {
                cur.header.old_path = None;
                if cur.header.status == Status::Modified {
                    cur.header.status = Status::Added;
                }
            } else {
                cur.header.old_path = p;
            }
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let p = parse_header_path(rest, "b/");
            if p.is_none() {
                cur.header.new_path = None;
                if cur.header.status == Status::Modified {
                    cur.header.status = Status::Deleted;
                }
            } else {
                cur.header.new_path = p;
            }
        }
    }

    if let Some(last) = current.take() {
        results.push(last.finish(diff));
    }

    results
}

const MAX_WORD_DIFF_BYTES: usize = 2_000;
const MAX_LCS_CELLS: usize = 65_536;

fn tokenize_words(s: &str) -> Vec<Range<usize>> {
    let mut tokens = Vec::new();
    let mut chars = s.char_indices().peekable();

    while let Some(&(start, c)) = chars.peek() {
        if c.is_alphanumeric() || c == '_' {
            chars.next();
            let mut end = start + c.len_utf8();
            while let Some(&(idx, next_c)) = chars.peek() {
                if next_c.is_alphanumeric() || next_c == '_' {
                    chars.next();
                    end = idx + next_c.len_utf8();
                } else {
                    break;
                }
            }
            tokens.push(start..end);
        } else if c.is_whitespace() {
            chars.next();
            let mut end = start + c.len_utf8();
            while let Some(&(idx, next_c)) = chars.peek() {
                if next_c.is_whitespace() {
                    chars.next();
                    end = idx + next_c.len_utf8();
                } else {
                    break;
                }
            }
            tokens.push(start..end);
        } else {
            chars.next();
            tokens.push(start..(start + c.len_utf8()));
        }
    }

    tokens
}

fn merge_ranges(s: &str, raw: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(raw.len());
    for r in raw {
        if r.start >= r.end {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && (last.end == r.start
                || (last.end < r.start
                    && s.get(last.end..r.start).is_some_and(|gap| gap.chars().all(char::is_whitespace))))
        {
            last.end = r.end;
            continue;
        }
        merged.push(r);
    }
    merged
}

fn non_ws_len(s: &str) -> usize {
    if s.chars().all(char::is_whitespace) { 0 } else { s.len() }
}

/// The changed parts of a replaced line, as byte ranges on char boundaries: (in old, in new).
/// Word based. Returns empty vectors when the lines have too little in common (less than about 30 % shared)
/// or are longer than 2,000 bytes, because then marking words only adds noise.
pub fn changed_words(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old.len() > MAX_WORD_DIFF_BYTES || new.len() > MAX_WORD_DIFF_BYTES || old == new {
        return (Vec::new(), Vec::new());
    }
    if old.is_empty() || new.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let old_toks = tokenize_words(old);
    let new_toks = tokenize_words(new);
    let m = old_toks.len();
    let n = new_toks.len();

    let mut prefix = 0;
    while prefix < m && prefix < n && old[old_toks[prefix].clone()] == new[new_toks[prefix].clone()] {
        prefix += 1;
    }

    let mut suffix = 0;
    while prefix + suffix < m
        && prefix + suffix < n
        && old[old_toks[m - 1 - suffix].clone()] == new[new_toks[n - 1 - suffix].clone()]
    {
        suffix += 1;
    }

    let old_mid = &old_toks[prefix..m - suffix];
    let new_mid = &new_toks[prefix..n - suffix];
    let a = old_mid.len();
    let b = new_mid.len();

    let mut shared_total: usize = 0;
    let mut shared_non_ws: usize = 0;
    for tok in &old_toks[..prefix] {
        let slice = &old[tok.clone()];
        shared_total += slice.len();
        shared_non_ws += non_ws_len(slice);
    }
    for tok in &old_toks[m - suffix..] {
        let slice = &old[tok.clone()];
        shared_total += slice.len();
        shared_non_ws += non_ws_len(slice);
    }

    let mut old_changed = Vec::new();
    let mut new_changed = Vec::new();

    if a == 0 || b == 0 {
        old_changed.extend(old_mid.iter().cloned());
        new_changed.extend(new_mid.iter().cloned());
    } else if (a + 1).saturating_mul(b + 1) <= MAX_LCS_CELLS {
        let cols = b + 1;
        let mut dp = vec![0u16; (a + 1) * cols];
        for i in (0..a).rev() {
            let o_str = &old[old_mid[i].clone()];
            for j in (0..b).rev() {
                if o_str == &new[new_mid[j].clone()] {
                    dp[i * cols + j] = dp[(i + 1) * cols + (j + 1)] + 1;
                } else {
                    dp[i * cols + j] = dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)]);
                }
            }
        }

        let mut i = 0;
        let mut j = 0;
        while i < a && j < b {
            let o_str = &old[old_mid[i].clone()];
            if o_str == &new[new_mid[j].clone()] {
                shared_total += o_str.len();
                shared_non_ws += non_ws_len(o_str);
                i += 1;
                j += 1;
            } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
                old_changed.push(old_mid[i].clone());
                i += 1;
            } else {
                new_changed.push(new_mid[j].clone());
                j += 1;
            }
        }
        while i < a {
            old_changed.push(old_mid[i].clone());
            i += 1;
        }
        while j < b {
            new_changed.push(new_mid[j].clone());
            j += 1;
        }
    } else {
        // Table too large: fall back to the trimmed middle.
        old_changed.extend(old_mid.iter().cloned());
        new_changed.extend(new_mid.iter().cloned());
    }

    let old_non_ws: usize = old_toks.iter().map(|t| non_ws_len(&old[t.clone()])).sum();
    let new_non_ws: usize = new_toks.iter().map(|t| non_ws_len(&new[t.clone()])).sum();
    let denom_non_ws = old_non_ws.max(new_non_ws);

    let enough_shared = if denom_non_ws > 0 {
        shared_non_ws * 10 >= denom_non_ws * 3
    } else {
        let denom_total = old.len().max(new.len());
        shared_total * 10 >= denom_total * 3
    };

    if !enough_shared {
        return (Vec::new(), Vec::new());
    }

    (merge_ranges(old, old_changed), merge_ranges(new, new_changed))
}

/// For one file: the ranges to emphasize per row index, for removed/added runs of equal length paired line by line.
pub fn emphasis(diff: &FileDiff, rows: Range<usize>) -> Vec<(usize, Vec<Range<usize>>)> {
    let len = diff.rows.len();
    let req_start = rows.start.min(len);
    let req_end = rows.end.min(len);
    if req_start >= req_end {
        return Vec::new();
    }

    // Expand backwards to include the start of any Removed/Added block overlapping `req_start`.
    let mut scan = req_start;
    while scan > 0 && matches!(diff.rows[scan - 1].kind, RowKind::Removed | RowKind::Added | RowKind::NoNewline) {
        scan -= 1;
    }

    let mut out = Vec::new();
    let mut i = scan;
    while i < req_end {
        if diff.rows[i].kind != RowKind::Removed {
            i += 1;
            continue;
        }

        let rem_start = i;
        while i < len && diff.rows[i].kind == RowKind::Removed {
            i += 1;
        }
        let rem_end = i;

        if i < len && diff.rows[i].kind == RowKind::NoNewline {
            i += 1;
        }

        let add_start = i;
        while i < len && diff.rows[i].kind == RowKind::Added {
            i += 1;
        }
        let add_end = i;

        let rem_count = rem_end - rem_start;
        let add_count = add_end - add_start;
        if rem_count == add_count && rem_count > 0 {
            let mut add_entries = Vec::new();
            for k in 0..rem_count {
                let r_idx = rem_start + k;
                let a_idx = add_start + k;
                let r_in = r_idx >= req_start && r_idx < req_end;
                let a_in = a_idx >= req_start && a_idx < req_end;
                if !r_in && !a_in {
                    continue;
                }
                let (old_ranges, new_ranges) = changed_words(diff.line(r_idx), diff.line(a_idx));
                if r_in && !old_ranges.is_empty() {
                    out.push((r_idx, old_ranges));
                }
                if a_in && !new_ranges.is_empty() {
                    add_entries.push((a_idx, new_ranges));
                }
            }
            out.extend(add_entries);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn line_numbers_and_counts() {
        let patch = "\
@@ -10,4 +20,5 @@ fn demo() {
 ctx1
-old1
+new1
+new2
 ctx2
";
        let diff = FileDiff::parse(Arc::from(patch));
        assert_eq!(diff.additions, 2);
        assert_eq!(diff.deletions, 1);
        assert_eq!(diff.rows.len(), 6);

        assert_eq!(diff.rows[0].kind, RowKind::Hunk);
        assert_eq!(diff.rows[0].old, None);
        assert_eq!(diff.rows[0].new, None);
        assert_eq!(diff.line(0), "@@ -10,4 +20,5 @@ fn demo() {");

        assert_eq!(diff.rows[1].kind, RowKind::Context);
        assert_eq!(diff.rows[1].old, Some(10));
        assert_eq!(diff.rows[1].new, Some(20));
        assert_eq!(diff.line(1), "ctx1");

        assert_eq!(diff.rows[2].kind, RowKind::Removed);
        assert_eq!(diff.rows[2].old, Some(11));
        assert_eq!(diff.rows[2].new, None);
        assert_eq!(diff.line(2), "old1");

        assert_eq!(diff.rows[3].kind, RowKind::Added);
        assert_eq!(diff.rows[3].old, None);
        assert_eq!(diff.rows[3].new, Some(21));
        assert_eq!(diff.line(3), "new1");

        assert_eq!(diff.rows[4].kind, RowKind::Added);
        assert_eq!(diff.rows[4].old, None);
        assert_eq!(diff.rows[4].new, Some(22));
        assert_eq!(diff.line(4), "new2");

        assert_eq!(diff.rows[5].kind, RowKind::Context);
        assert_eq!(diff.rows[5].old, Some(12));
        assert_eq!(diff.rows[5].new, Some(23));
        assert_eq!(diff.line(5), "ctx2");

        // Out-of-bounds line() never panics.
        assert_eq!(diff.line(999), "");
    }

    #[test]
    fn optional_counts_and_empty_context_line() {
        let patch = "@@ -1 +1,2 @@\n\n+added\n";
        let diff = FileDiff::parse(Arc::from(patch));
        assert_eq!(diff.rows.len(), 3);
        assert_eq!(diff.rows[1].kind, RowKind::Context);
        assert_eq!(diff.rows[1].old, Some(1));
        assert_eq!(diff.rows[1].new, Some(1));
        assert_eq!(diff.line(1), "");
        assert_eq!(diff.rows[2].kind, RowKind::Added);
        assert_eq!(diff.rows[2].new, Some(2));
        assert_eq!(diff.line(2), "added");
    }

    #[test]
    fn content_lines_starting_with_hunk_or_header_markers() {
        let patch = "\
@@ -1,3 +1,3 @@
 before
-@@ -99,9 +99,9 @@ fake hunk
+--- fake header
---- removed triple dash
+diff --git a/x b/x
@@ -20,1 +20,1 @@
@@ bare hunk-like line inside hunk
";
        let diff = FileDiff::parse(Arc::from(patch));
        assert_eq!(diff.rows.len(), 8);
        assert_eq!(diff.rows[0].kind, RowKind::Hunk);
        assert_eq!(diff.rows[2].kind, RowKind::Removed);
        assert_eq!(diff.line(2), "@@ -99,9 +99,9 @@ fake hunk");
        assert_eq!(diff.rows[3].kind, RowKind::Added);
        assert_eq!(diff.line(3), "--- fake header");
        assert_eq!(diff.rows[4].kind, RowKind::Removed);
        assert_eq!(diff.line(4), "--- removed triple dash");
        assert_eq!(diff.rows[5].kind, RowKind::Added);
        assert_eq!(diff.line(5), "diff --git a/x b/x");
        assert_eq!(diff.rows[6].kind, RowKind::Hunk);
        assert_eq!(diff.rows[7].kind, RowKind::Context);
        assert_eq!(diff.line(7), "@@ bare hunk-like line inside hunk");

        // Also verify parse_git does not split a file on content lines starting with `--- ` or `@@`.
        let git_diff = format!("diff --git a/doc.md b/doc.md\n--- a/doc.md\n+++ b/doc.md\n{patch}");
        let files = parse_git(&git_diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].1.rows.len(), 8);
    }

    #[test]
    fn no_newline_marker() {
        let patch = "\
@@ -1,2 +1,2 @@
 line1
-old_last
\\ No newline at end of file
+new_last
\\ No newline at end of file
";
        let diff = FileDiff::parse(Arc::from(patch));
        assert_eq!(diff.rows.len(), 6);
        assert_eq!(diff.rows[3].kind, RowKind::NoNewline);
        assert_eq!(diff.rows[3].old, None);
        assert_eq!(diff.rows[3].new, None);
        assert_eq!(diff.line(3), "\\ No newline at end of file");
        assert_eq!(diff.rows[5].kind, RowKind::NoNewline);
        assert_eq!(diff.line(5), "\\ No newline at end of file");
    }

    #[test]
    fn crlf_handling() {
        let git_diff = "diff --git a/foo.txt b/foo.txt\r\n--- a/foo.txt\r\n+++ b/foo.txt\r\n@@ -1,2 +1,2 @@\r\n keep\r\n-old\r\n+new\r\n";
        let files = parse_git(git_diff);
        assert_eq!(files.len(), 1);
        let (hdr, diff) = &files[0];
        assert_eq!(hdr.old_path.as_deref(), Some("foo.txt"));
        assert_eq!(hdr.new_path.as_deref(), Some("foo.txt"));
        assert_eq!(hdr.status, Status::Modified);
        assert_eq!(diff.rows.len(), 4);
        assert_eq!(diff.line(0), "@@ -1,2 +1,2 @@");
        assert_eq!(diff.line(1), "keep");
        assert_eq!(diff.line(2), "old");
        assert_eq!(diff.line(3), "new");
        for i in 0..diff.rows.len() {
            assert!(!diff.line(i).contains('\r'));
        }
    }

    #[test]
    fn split_pairing_both_directions() {
        // More removed than added, then more added than removed.
        let patch = "\
@@ -1,5 +1,5 @@
-r1
-r2
-r3
+a1
 mid
-r4
+a2
+a3
+a4
";
        let diff = FileDiff::parse(Arc::from(patch));
        let pairs = diff.split();
        assert_eq!(
            pairs,
            vec![
                (Some(0), Some(0)), // hunk
                (Some(1), Some(4)), // r1 / a1
                (Some(2), None),    // r2 / -
                (Some(3), None),    // r3 / -
                (Some(5), Some(5)), // mid
                (Some(6), Some(7)), // r4 / a2
                (None, Some(8)),    // - / a3
                (None, Some(9)),    // - / a4
            ]
        );
    }

    #[test]
    fn parse_git_quoted_paths_and_spaces() {
        let git_diff = "\
diff --git \"a/dir/\\303\\244.txt\" \"b/dir/\\303\\244.txt\"
index 1234567..89abcdef 100644
--- \"a/dir/\\303\\244.txt\"
+++ \"b/dir/\\303\\244.txt\"
@@ -1 +1 @@
-a
+b
diff --git a/my folder/hello world.txt b/my folder/hello world.txt
index 1111111..2222222 100644
--- a/my folder/hello world.txt
+++ b/my folder/hello world.txt
@@ -1 +1 @@
-x
+y
";
        let files = parse_git(git_diff);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].0.old_path.as_deref(), Some("dir/ä.txt"));
        assert_eq!(files[0].0.new_path.as_deref(), Some("dir/ä.txt"));
        assert_eq!(files[1].0.old_path.as_deref(), Some("my folder/hello world.txt"));
        assert_eq!(files[1].0.new_path.as_deref(), Some("my folder/hello world.txt"));
    }

    #[test]
    fn parse_git_rename_copy_modes_and_dev_null() {
        let git_diff = "\
diff --git a/old.rs b/new.rs
similarity index 100%
rename from old.rs
rename to new.rs
diff --git a/src.rs b/dst.rs
similarity index 95%
copy from src.rs
copy to dst.rs
--- a/src.rs
+++ b/dst.rs
@@ -1 +1 @@
-a
+b
diff --git a/added.txt b/added.txt
new file mode 100644
--- /dev/null
+++ b/added.txt
@@ -0,0 +1 @@
+hello
diff --git a/gone.txt b/gone.txt
deleted file mode 100644
--- a/gone.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye
diff --git a/script.sh b/script.sh
old mode 100644
new mode 100755
";
        let files = parse_git(git_diff);
        assert_eq!(files.len(), 5);

        assert_eq!(files[0].0.status, Status::Renamed);
        assert_eq!(files[0].0.old_path.as_deref(), Some("old.rs"));
        assert_eq!(files[0].0.new_path.as_deref(), Some("new.rs"));
        assert_eq!(files[0].0.similarity, Some(100));
        assert!(files[0].1.rows.is_empty());

        assert_eq!(files[1].0.status, Status::Copied);
        assert_eq!(files[1].0.similarity, Some(95));
        assert_eq!(files[1].1.rows.len(), 3);

        assert_eq!(files[2].0.status, Status::Added);
        assert_eq!(files[2].0.old_path, None);
        assert_eq!(files[2].0.new_path.as_deref(), Some("added.txt"));
        assert_eq!(files[2].0.new_mode.as_deref(), Some("100644"));

        assert_eq!(files[3].0.status, Status::Deleted);
        assert_eq!(files[3].0.old_path.as_deref(), Some("gone.txt"));
        assert_eq!(files[3].0.new_path, None);
        assert_eq!(files[3].0.old_mode.as_deref(), Some("100644"));

        assert_eq!(files[4].0.status, Status::ModeChanged);
        assert_eq!(files[4].0.old_mode.as_deref(), Some("100644"));
        assert_eq!(files[4].0.new_mode.as_deref(), Some("100755"));
    }

    #[test]
    fn parse_git_binary_files() {
        let git_diff = "\
diff --git a/a.png b/a.png
index 111..222 100644
Binary files a/a.png and b/a.png differ
diff --git a/b.bin b/b.bin
new file mode 100644
index 000..333
GIT binary patch
literal 4
LcmZQzU|<0R00031

literal 0
HcmV?d00001

diff --git a/c.txt b/c.txt
--- a/c.txt
+++ b/c.txt
@@ -1 +1 @@
-x
+y
";
        let files = parse_git(git_diff);
        assert_eq!(files.len(), 3);
        assert!(files[0].0.binary);
        assert!(files[0].1.rows.is_empty());
        assert!(files[1].0.binary);
        assert_eq!(files[1].0.status, Status::Added);
        assert!(files[1].1.rows.is_empty());
        assert!(!files[2].0.binary);
        assert_eq!(files[2].1.rows.len(), 3);
    }

    #[test]
    fn combined_diff_does_not_panic() {
        let patch = "\
@@@ -1,2 -1,2 +1,3 @@@
  common
++added_in_merge
--removed
";
        let diff = FileDiff::parse(Arc::from(patch));
        assert_eq!(diff.rows[0].kind, RowKind::Hunk);
        assert_eq!(diff.rows.len(), 4);
        assert_eq!(diff.line(1), "common");
        assert_eq!(diff.line(2), "added_in_merge");
        assert_eq!(diff.line(3), "removed");
    }

    #[test]
    fn unicode_word_changes_on_char_boundaries() {
        let old = "let café = älter + 1;";
        let new = "let café = jünger + 1;";
        let (old_r, new_r) = changed_words(old, new);
        assert_eq!(old_r.len(), 1);
        assert_eq!(new_r.len(), 1);
        assert!(old.is_char_boundary(old_r[0].start) && old.is_char_boundary(old_r[0].end));
        assert!(new.is_char_boundary(new_r[0].start) && new.is_char_boundary(new_r[0].end));
        assert_eq!(&old[old_r[0].clone()], "älter");
        assert_eq!(&new[new_r[0].clone()], "jünger");

        // Adjacent changes separated only by whitespace merge into one range.
        let o2 = "let foo bar = 1;";
        let n2 = "let baz qux = 1;";
        let (or2, nr2) = changed_words(o2, n2);
        assert_eq!(or2.len(), 1);
        assert_eq!(nr2.len(), 1);
        assert_eq!(&o2[or2[0].clone()], "foo bar");
        assert_eq!(&n2[nr2[0].clone()], "baz qux");
    }

    #[test]
    fn unrelated_and_long_lines_give_nothing() {
        let (o, n) = changed_words("fn alpha() { println!(\"hello\"); }", "struct Beta { count: usize }");
        assert!(o.is_empty());
        assert!(n.is_empty());

        let long_a = "a ".repeat(1100);
        let long_b = format!("{long_a}b");
        let (ol, nl) = changed_words(&long_a, &long_b);
        assert!(ol.is_empty());
        assert!(nl.is_empty());
    }

    #[test]
    fn emphasis_pairs_equal_length_runs() {
        let patch = "\
@@ -1,4 +1,5 @@
-let foo = 1;
-let bar = 2;
+let foo = 10;
+let bar = 20;
 mid
-only_one
+two_a
+two_b
";
        let diff = FileDiff::parse(Arc::from(patch));
        let em = emphasis(&diff, 0..diff.rows.len());
        assert_eq!(em.len(), 4);
        assert_eq!(em[0].0, 1);
        assert_eq!(&diff.line(1)[em[0].1[0].clone()], "1");
        assert_eq!(em[1].0, 2);
        assert_eq!(&diff.line(2)[em[1].1[0].clone()], "2");
        assert_eq!(em[2].0, 3);
        assert_eq!(&diff.line(3)[em[2].1[0].clone()], "10");
        assert_eq!(em[3].0, 4);
        assert_eq!(&diff.line(4)[em[3].1[0].clone()], "20");
    }

    #[test]
    fn never_panics_on_garbage() {
        let cases = [
            "",
            "@@",
            "@@ - + @@\n",
            "@@@ -1,99999999999999999999 +1 @@\n\u{00e9}\n",
            "diff --git \"\n--- \"\n+++ \"\n\\x\n",
            "diff --git a/\\777 b/\\999\n",
        ];
        for c in cases {
            let _ = FileDiff::parse(Arc::from(c));
            let _ = parse_git(c);
        }
    }

    #[test]
    fn performance_300k_lines() {
        let mut s = String::with_capacity(300_000 * 32);
        let hunks = 3_000;
        let lines_per_hunk = 100;
        for h in 0..hunks {
            let start = h * 50 + 1;
            use std::fmt::Write;
            let _ = writeln!(s, "@@ -{start},50 +{start},50 @@ fn hunk_{h}() {{");
            for i in 0..(lines_per_hunk / 2) {
                let _ = writeln!(s, "-    let old_value_{i} = compute({i});");
                let _ = writeln!(s, "+    let new_value_{i} = compute({i});");
            }
        }
        let arc: Arc<str> = Arc::from(s);
        let t0 = Instant::now();
        let diff = FileDiff::parse(arc);
        let elapsed = t0.elapsed();
        assert_eq!(diff.rows.len(), hunks * (lines_per_hunk + 1));
        assert_eq!(diff.additions, (hunks * lines_per_hunk / 2) as u32);
        assert_eq!(diff.deletions, (hunks * lines_per_hunk / 2) as u32);
        eprintln!("Parsed {} rows in {:?}", diff.rows.len(), elapsed);
        assert!(elapsed.as_secs_f64() < 1.0, "took too long: {elapsed:?}");
    }

    #[test]
    fn random_diffs_never_panic_or_hang() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut state = 0x9e37_79b9_7f4a_7c15_u64;
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let pieces = [
                "diff --git a/x b/y\n",
                "diff --git \"a/\\303\\251\" \"b/x\"\n",
                "diff --git a/é b/🚀\n",
                "diff --cc f\n",
                "--- a/x\n",
                "+++ b/y\n",
                "--- /dev/null\n",
                "+++ /dev/null\n",
                "rename from a/é\n",
                "rename to b/🚀\n",
                "similarity index 999%\n",
                "Binary files a and b differ\n",
                "GIT binary patch\n",
                "@@ -1,3 +1,4 @@\n",
                "@@ -0,0 +4294967295,4294967295 @@ fn\n",
                "@@ -99999999999999999999,1 +1,0 @@\n",
                "@@@ -1,2 -1,2 +1,3 @@@\n",
                "@@@@ -1 +1 @@@@\n",
                "@@ - + @@\n",
                "@@ -1,2 +1,2",
                "+",
                "-",
                " ",
                "++",
                "--",
                "+-",
                "\\ No newline at end of file\n",
                "é",
                "🚀",
                "日本語",
                "\"\\777",
                "\r\n",
                "\n",
            ];
            let mut buf = String::new();
            let mut prev = String::new();
            for i in 0..300 {
                buf.clear();
                let count = (next() % 50) as usize + 1;
                for _ in 0..count {
                    buf.push_str(pieces[(next() as usize) % pieces.len()]);
                }
                if i % 60 == 0 {
                    buf.push('+');
                    buf.push_str(&"é🚀x ".repeat(1_000));
                    buf.push('\n');
                }
                let parsed = FileDiff::parse(Arc::from(buf.as_str()));
                for row in 0..parsed.rows.len() {
                    let _ = parsed.line(row);
                }
                let _ = parsed.split();
                let _ = parse_git(&buf);
                let (a, b) = changed_words(&prev, &buf);
                for r in a {
                    let _ = &prev[r];
                }
                for r in b {
                    let _ = &buf[r];
                }
                std::mem::swap(&mut prev, &mut buf);
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(4)).expect("diff random run timed out or panicked");
    }
}
