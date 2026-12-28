//! Expanding tabs to column stops, and mapping ranges back and forth so copying keeps tabs.

use std::ops::Range;

use unicode_width::UnicodeWidthChar;

/// Display width of a character in terminal/code columns.
fn char_cols(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

/// Expands `\t` to spaces up to the next multiple of `tab_width` columns.
pub fn expand(raw: &str, tab_width: usize) -> String {
    let tab_width = tab_width.max(1);
    if !raw.contains('\t') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut col = 0usize;
    for c in raw.chars() {
        if c == '\t' {
            let spaces = tab_width - (col % tab_width);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else {
            out.push(c);
            col += char_cols(c);
        }
    }
    out
}

/// Maps a byte offset in `raw` to the corresponding byte offset in `expand(raw, tab_width)`.
pub fn raw_to_shown(raw: &str, byte: usize, tab_width: usize) -> usize {
    let tab_width = tab_width.max(1);
    let byte = raw.floor_char_boundary(byte.min(raw.len()));
    if !raw.as_bytes()[..byte].contains(&b'\t') {
        return byte;
    }
    let mut col = 0usize;
    let mut shown = 0usize;
    for (i, c) in raw.char_indices() {
        if i >= byte {
            break;
        }
        if c == '\t' {
            let spaces = tab_width - (col % tab_width);
            col += spaces;
            shown += spaces;
        } else {
            col += char_cols(c);
            shown += c.len_utf8();
        }
    }
    shown
}

/// Maps a byte range in `raw` to the corresponding byte range in `expand(raw, tab_width)`.
pub fn map_range(raw: &str, range: Range<usize>, tab_width: usize) -> Range<usize> {
    raw_to_shown(raw, range.start, tab_width)..raw_to_shown(raw, range.end, tab_width)
}

/// Extracts the original text (with `\t` intact) corresponding to `shown_range` in `expand(raw, tab_width)`.
pub fn copy_slice(raw: &str, shown_range: Range<usize>, tab_width: usize) -> String {
    if shown_range.start >= shown_range.end {
        return String::new();
    }
    let tab_width = tab_width.max(1);
    if !raw.contains('\t') {
        let start = shown_range.start.min(raw.len());
        let end = shown_range.end.min(raw.len());
        return raw.get(start..end).unwrap_or_default().to_string();
    }
    let mut out = String::new();
    let mut col = 0usize;
    let mut shown = 0usize;
    for c in raw.chars() {
        let (width, shown_len) = if c == '\t' {
            let spaces = tab_width - (col % tab_width);
            (spaces, spaces)
        } else {
            (char_cols(c), c.len_utf8())
        };
        let char_end = shown + shown_len;
        if shown < shown_range.end && char_end > shown_range.start {
            out.push(c);
        }
        col += width;
        shown = char_end;
        if shown >= shown_range.end {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_tabs_to_column_stops() {
        assert_eq!(expand("\ta", 4), "    a");
        assert_eq!(expand("\ta", 2), "  a");
        assert_eq!(expand("\ta", 8), "        a");
        // Tab in the middle of a line stops at the next multiple of tab_width.
        assert_eq!(expand("a\tb", 4), "a   b");
        assert_eq!(expand("ab\tc", 4), "ab  c");
        assert_eq!(expand("abc\td", 4), "abc d");
        assert_eq!(expand("abcd\te", 4), "abcd    e");
        assert_eq!(expand("a\tb\tc", 4), "a   b   c");
        assert_eq!(expand("a\tb", 2), "a b");
        assert_eq!(expand("ab\tc", 8), "ab      c");
    }

    #[test]
    fn wide_characters_advance_two_columns() {
        // '中' is 2 columns wide (3 UTF-8 bytes).
        assert_eq!(expand("中\ta", 4), "中  a");
        assert_eq!(expand("中a\tb", 4), "中a b");
        assert_eq!(expand("中ab\tc", 4), "中ab    c");
        assert_eq!(expand("中\ta", 8), "中      a");
        assert_eq!(expand("中\ta", 2), "中  a");
        // Combining acute accent has width 0: "e\u{0301}" is 1 column wide.
        assert_eq!(expand("e\u{0301}\tx", 4), "e\u{0301}   x");
    }

    #[test]
    fn maps_ranges_across_tabs_and_wide_chars() {
        let raw = "a\t中\tfoo";
        let shown = expand(raw, 4);
        assert_eq!(shown, "a   中  foo");
        let start = raw.find("foo").unwrap();
        let mapped = map_range(raw, start..start + 3, 4);
        assert_eq!(&shown[mapped], "foo");

        let mid = raw.find('中').unwrap();
        let mapped_cjk = map_range(raw, mid..mid + '中'.len_utf8(), 4);
        assert_eq!(&shown[mapped_cjk], "中");
        // Mid-character byte index does not panic.
        assert_eq!(raw_to_shown(raw, mid + 1, 4), raw_to_shown(raw, mid, 4));
    }

    #[test]
    fn copying_restores_tabs_for_whole_and_partial_lines() {
        let raw = "a\t中\tfoo";
        let shown = expand(raw, 4);
        assert_eq!(copy_slice(raw, 0..shown.len(), 4), raw);
        let foo_start = shown.find("foo").unwrap();
        assert_eq!(copy_slice(raw, foo_start..shown.len(), 4), "foo");
        assert_eq!(copy_slice(raw, 0..1, 4), "a");
        // Selecting from the first tab through '中' keeps the tab.
        let cjk_end = shown.find('中').unwrap() + '中'.len_utf8();
        assert_eq!(copy_slice(raw, 1..cjk_end, 4), "\t中");
        assert_eq!(copy_slice(raw, 0..0, 4), "");
    }
}
