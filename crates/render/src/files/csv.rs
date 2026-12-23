//! CSV and TSV: a table with the line of every row.

use std::{cmp::Ordering, ops::Range};

/// Cells of one row that are kept. More of them are only counted.
pub const MAX_COLUMNS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    /// Where its cells start in `cells`.
    first: u32,
    kept: u32,
    /// Cells in the file, kept or not.
    count: u32,
    line: u32,
}

/// The first row is the head. Cells lie in one text, so a large file stays small in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    text: String,
    cells: Vec<Range<u32>>,
    rows: Vec<Row>,
    /// Cells in the head, kept or not.
    columns: usize,
    /// The line of a quote that is never closed. Everything after it is one cell.
    pub open_quote: Option<usize>,
}

/// What stands between the cells: a tab for `.tsv`, and a `;` where the first line has no comma.
pub fn separator(path: &str, text: &str) -> char {
    let first = text.lines().next().unwrap_or_default();
    if path.to_ascii_lowercase().ends_with(".tsv") {
        '\t'
    } else if !first.contains(',') && first.contains(';') {
        ';'
    } else {
        ','
    }
}

impl Table {
    pub fn parse(text: &str, separator: char) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut table = Self { text: String::with_capacity(text.len()), ..Self::default() };
        // Offsets are 32 bits wide. The app asks for far less than that.
        let mut end = text.len().min(u32::MAX as usize);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let mut chars = text[..end].chars().peekable();
        let mut line = 1;
        while chars.peek().is_some() {
            let mut row = Row { first: table.cells.len() as u32, kept: 0, count: 0, line };
            let mut blank = true;
            loop {
                let start = table.text.len();
                let quoted = chars.next_if_eq(&'"').is_some();
                let opened = line;
                let mut inside = quoted;
                let ended = loop {
                    let Some(c) = chars.next() else {
                        if inside {
                            table.open_quote = Some(opened as usize);
                        }
                        break true;
                    };
                    if c == '\n' {
                        line += 1;
                    }
                    match c {
                        '"' if inside => {
                            if chars.next_if_eq(&'"').is_some() {
                                table.text.push('"');
                            } else {
                                inside = false;
                            }
                        }
                        _ if inside => table.text.push(c),
                        '\n' => break true,
                        '\r' if chars.peek().is_none_or(|c| *c == '\n') => {}
                        _ if c == separator => break false,
                        _ => table.text.push(c),
                    }
                };
                row.count += 1;
                blank &= !quoted && ended && row.count == 1 && table.text.len() == start;
                if (row.kept as usize) < MAX_COLUMNS {
                    table.cells.push(start as u32..table.text.len() as u32);
                    row.kept += 1;
                } else {
                    table.text.truncate(start);
                }
                if ended {
                    break;
                }
            }
            if blank {
                table.cells.truncate(row.first as usize);
                continue;
            }
            if table.rows.is_empty() {
                table.columns = row.count as usize;
            }
            table.rows.push(row);
        }
        table
    }

    /// Columns that are drawn.
    pub fn columns(&self) -> usize {
        self.columns.min(MAX_COLUMNS)
    }

    /// Columns in the head that aren't kept.
    pub fn more_columns(&self) -> usize {
        self.columns - self.columns()
    }

    /// Rows below the head.
    pub fn len(&self) -> usize {
        self.rows.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn cell_of(&self, row: usize, column: usize) -> &str {
        let cell = self.rows.get(row).filter(|r| column < r.kept as usize);
        let range = cell.and_then(|r| self.cells.get(r.first as usize + column));
        range.and_then(|r| self.text.get(r.start as usize..r.end as usize)).unwrap_or_default()
    }

    pub fn head(&self, column: usize) -> &str {
        self.cell_of(0, column)
    }

    pub fn cell(&self, row: usize, column: usize) -> &str {
        self.cell_of(row + 1, column)
    }

    /// The line where a row starts, from 1.
    pub fn line(&self, row: usize) -> usize {
        self.rows.get(row + 1).map_or(0, |r| r.line as usize)
    }

    /// How many cells a row has, if that isn't what the head has.
    pub fn wrong(&self, row: usize) -> Option<usize> {
        let count = self.rows.get(row + 1)?.count as usize;
        (count != self.columns).then_some(count)
    }

    pub fn wrong_rows(&self) -> usize {
        (0..self.len()).filter(|row| self.wrong(*row).is_some()).count()
    }

    /// The rows with `needle` in a cell, sorted by a column: numbers by value, words after them, empty cells last.
    pub fn order(&self, sort: Option<(usize, bool)>, needle: &str) -> Vec<u32> {
        let needle = needle.trim().to_lowercase();
        let has = |row: &u32| {
            let columns = self.rows[*row as usize + 1].kept as usize;
            (0..columns).any(|c| self.cell(*row as usize, c).to_lowercase().contains(&needle))
        };
        let mut rows: Vec<u32> = (0..self.len() as u32).filter(|row| needle.is_empty() || has(row)).collect();
        let Some((column, down)) = sort else { return rows };
        let key = |row: u32| {
            let text = self.cell(row as usize, column).trim();
            (text.parse::<f64>().ok().filter(|n| !n.is_nan()), text.to_lowercase())
        };
        let mut keyed: Vec<_> = rows.iter().map(|row| (key(*row), *row)).collect();
        keyed.sort_by(|((a, a_text), _), ((b, b_text), _)| {
            let turn = |order: Ordering| if down { order.reverse() } else { order };
            a_text.is_empty().cmp(&b_text.is_empty()).then_with(|| {
                turn(match (a, b) {
                    (Some(a), Some(b)) => a.total_cmp(b),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => a_text.cmp(b_text),
                })
            })
        });
        rows.clear();
        rows.extend(keyed.into_iter().map(|(_, row)| row));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(table: &Table) -> Vec<Vec<&str>> {
        (0..table.len()).map(|r| (0..table.columns()).map(|c| table.cell(r, c)).collect()).collect()
    }

    #[test]
    fn quotes_hold_separators_lines_and_quotes() {
        let table = Table::parse("\u{feff}name,note\r\nada,\"a, \"\"b\"\"\nc\"\r\n\r\nmona,\r\n", ',');
        assert_eq!((table.head(0), table.head(1), table.columns()), ("name", "note", 2));
        assert_eq!(rows(&table), [["ada", "a, \"b\"\nc"], ["mona", ""]]);
        assert_eq!((table.line(0), table.line(1)), (2, 5));
        assert_eq!((table.wrong_rows(), table.open_quote), (0, None));
    }

    #[test]
    fn a_wrong_number_of_cells_is_marked() {
        let table = Table::parse("a\tb\n1\t2\n1\n1\t2\t3\n", '\t');
        assert_eq!([table.wrong(0), table.wrong(1), table.wrong(2)], [None, Some(1), Some(3)]);
        assert_eq!((table.line(2), table.wrong_rows()), (4, 2));
    }

    #[test]
    fn rows_are_sorted_and_searched() {
        let table = Table::parse("n,who\n10,ada\n9,Mona\n,x\nlow,priya\n", ',');
        assert_eq!(table.order(None, ""), [0, 1, 2, 3]);
        assert_eq!(table.order(Some((0, false)), ""), [1, 0, 3, 2]);
        assert_eq!(table.order(Some((0, true)), ""), [3, 0, 1, 2]);
        assert_eq!(table.order(None, "mona"), [1]);
    }

    #[test]
    fn broken_and_huge_files_do_no_harm() {
        let whole = "a,b\n\"é,1\",2\n\"open\n";
        for end in (0..=whole.len()).filter(|i| whole.is_char_boundary(*i)) {
            let table = Table::parse(&whole[..end], ',');
            table.order(Some((1, true)), "é");
        }
        assert_eq!(Table::parse(whole, ',').open_quote, Some(3));
        let wide = Table::parse(&",".repeat(1_000_000), ',');
        assert_eq!((wide.columns(), wide.more_columns()), (MAX_COLUMNS, 1_000_001 - MAX_COLUMNS));
        assert_eq!(wide.cells.len(), MAX_COLUMNS);

        let long: String = (0..100_000).map(|i| format!("{i},{}\n", i % 97)).collect();
        let table = Table::parse(&format!("i,v\n{long}"), ',');
        assert_eq!(table.len(), 100_000);
        assert_eq!(table.order(Some((1, true)), "")[0], 96);
    }

    #[test]
    fn the_separator_follows_name_and_first_line() {
        assert_eq!(separator("a.TSV", "a,b"), '\t');
        assert_eq!(separator("a.csv", "a;b\n1,2"), ';');
        assert_eq!(separator("a.csv", "a;b,c"), ',');
    }
}
