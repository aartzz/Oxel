//! An SQLite file: its tables, each with its first rows. It is only ever read.

use std::{path::Path, sync::Arc, time::Duration};

use gpui_kit::{prelude::*, *};
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use ui::{ActiveLook, Octicon, color, octicon};

use super::{notice, table::TableView};
use crate::bits::{grouped, hstack};

const ROWS: usize = 1_000;
const TABLES: usize = 500;
/// Letters of a value that are read.
const LETTERS: usize = 1_000;
/// A file can be made so that reading it never ends.
const LONGEST: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
struct Sheet {
    name: String,
    /// As CSV, for the view that shows those.
    text: Result<Arc<String>, String>,
    rows: usize,
    more: bool,
}

pub struct DatabaseView {
    sheets: Option<Result<Vec<Sheet>, String>>,
    chosen: usize,
    table: Option<Entity<TableView>>,
}

/// Whether these are the first bytes of an SQLite file.
pub fn is_database(start: &[u8]) -> bool {
    start.starts_with(b"SQLite format 3\0")
}

fn add(out: &mut String, value: &str) {
    let short = &value[..value.char_indices().nth(LETTERS).map_or(value.len(), |(at, _)| at)];
    out.push('"');
    out.push_str(&short.replace('"', "\"\""));
    out.push('"');
}

fn shown(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(n) => n.to_string(),
        ValueRef::Text(text) => String::from_utf8_lossy(&text[..text.len().min(LETTERS * 4)]).into_owned(),
        ValueRef::Blob(bytes) => format!("{} bytes", grouped(bytes.len() as u64)),
    }
}

/// The first rows of a table as CSV, how many there are, and whether there are more.
fn rows(db: &Connection, name: &str) -> rusqlite::Result<(String, usize, bool)> {
    let mut out = String::new();
    // `column_names` of a statement panics when a damaged file has names that aren't text.
    let mut names = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let mut names = names.query([name])?;
    while let Some(row) = names.next()? {
        if !out.is_empty() {
            out.push(',');
        }
        add(&mut out, &shown(row.get_ref(0)?));
    }
    let mut all = db.prepare(&format!("SELECT * FROM \"{}\" LIMIT {}", name.replace('"', "\"\""), ROWS + 1))?;
    let columns = all.column_count();
    out.push('\n');
    let (mut count, mut rows) = (0, all.query([])?);
    while let Some(row) = rows.next()? {
        if count == ROWS {
            return Ok((out, count, true));
        }
        for i in 0..columns {
            if i > 0 {
                out.push(',');
            }
            add(&mut out, &shown(row.get_ref(i)?));
        }
        out.push('\n');
        count += 1;
    }
    Ok((out, count, false))
}

fn read(file: &Path) -> Result<Vec<Sheet>, String> {
    let says = |e: rusqlite::Error| format!("This database can't be read: {e}.");
    // Its own `-wal` isn't in the repository, so nothing else belongs to the file and nothing may be written next to it.
    let address = format!("{}?immutable=1", sync::whole::address(file));
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(address, flags).map_err(says)?;
    // What the file says about functions and views isn't trusted.
    db.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA query_only = ON; PRAGMA cell_size_check = ON;")
        .map_err(says)?;
    let stop = db.get_interrupt_handle();
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if wait.recv_timeout(LONGEST) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            stop.interrupt();
        }
    });
    // Views could compute anything, and virtual tables need code that isn't here.
    let list = "SELECT name FROM sqlite_schema WHERE type = 'table' AND sql NOT LIKE 'CREATE VIRTUAL%' ORDER BY name";
    let mut names = db.prepare(&format!("{list} LIMIT {TABLES}")).map_err(says)?;
    let names = names.query_map([], |row| row.get::<_, String>(0)).map_err(says)?;
    let names: Vec<String> = names.collect::<Result<_, _>>().map_err(says)?;
    let sheet = |name: String| match rows(&db, &name) {
        Ok((text, rows, more)) => Sheet { name, text: Ok(Arc::new(text)), rows, more },
        Err(e) => Sheet { name, text: Err(format!("This table can't be read: {e}.")), rows: 0, more: false },
    };
    let sheets: Vec<_> = names.into_iter().map(sheet).collect();
    drop(done);
    if sheets.is_empty() { Err("This database has no tables.".into()) } else { Ok(sheets) }
}

impl DatabaseView {
    pub fn new(file: Arc<Path>, cx: &mut Context<Self>) -> Self {
        let work = cx.background_spawn(async move { read(&file) });
        cx.spawn(async move |this, cx| {
            let sheets = work.await;
            let _ = this.update(cx, |this, cx| {
                this.sheets = Some(sheets);
                this.choose(0, cx);
            });
        })
        .detach();
        Self { sheets: None, chosen: 0, table: None }
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        self.chosen = index;
        let sheet = self.sheets.as_ref().and_then(|s| s.as_ref().ok()).and_then(|sheets| sheets.get(index));
        let text = sheet.and_then(|sheet| sheet.text.clone().ok());
        self.table = text.map(|text| cx.new(|cx| TableView::new("table.csv", text, cx)));
        cx.notify();
    }

    pub fn table(&self) -> Option<&Entity<TableView>> {
        self.table.as_ref()
    }
}

impl Render for DatabaseView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let sheets = match &self.sheets {
            None => return div().size_full(),
            Some(Err(message)) => return notice(message.clone(), cx),
            Some(Ok(sheets)) => sheets,
        };
        let names = sheets.iter().enumerate().map(|(i, sheet)| {
            let on = i == self.chosen;
            let count = format!("{}{}", grouped(sheet.rows as u64), if sheet.more { "+" } else { "" });
            hstack(8.)
                .id(("sheet", i))
                .role(Role::Tab)
                .aria_label(sheet.name.clone())
                .aria_selected(on)
                .h(px(32.))
                .flex_none()
                .mx(px(8.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(on, |d| d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)))
                .child(octicon(Octicon::Table, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(sheet.name.clone()))
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(count))
        });
        let names = div()
            .id("sheets")
            .w(px(240.))
            .flex_none()
            .h_full()
            .py(px(8.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(color(p.border_default))
            .children(names);
        let chosen = &sheets[self.chosen];
        let body = match (&self.table, &chosen.text) {
            (Some(table), _) => div().size_full().child(table.clone()),
            (None, Err(message)) => notice(message.clone(), cx),
            (None, Ok(_)) => div(),
        };
        let more = chosen.more.then(|| {
            let says = format!("Only the first {} rows are shown.", grouped(ROWS as u64));
            div().flex_none().px(px(16.)).py(px(8.)).text_size(px(12.)).text_color(color(p.fg_muted)).child(says)
        });
        let table = div().flex_1().min_w_0().h_full().flex().flex_col();
        div().size_full().flex().child(names).child(table.child(div().flex_1().min_h_0().child(body)).children(more))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    const FILE: &[u8] = include_bytes!("../../../../testkit/src/demo/samples/missions.sqlite");

    #[test]
    fn a_database_shows_its_tables() {
        // An address must hold such a name.
        // Windows forbids a literal question mark. Keep its escaped form in the filename.
        let prefix = if cfg!(windows) { "a b%20%3F#" } else { "a b%20?#" };
        let dir = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
        let file = dir.path().join("a.sqlite");
        std::fs::write(&file, FILE).unwrap();
        let sheets = read(&file).unwrap();
        let names: Vec<_> = sheets.iter().map(|s| (s.name.as_str(), s.rows)).collect();
        assert_eq!(names, [("crew list", 3), ("empty", 0), ("mission", 40)]);
        let text = sheets[2].text.clone().unwrap();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(r#""id","name","launched","mass","photo""#));
        assert_eq!(lines.nth(1), Some(r#""2","Flight 2","2026-03-01","241","4 bytes""#));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(is_database(FILE));
    }

    #[test]
    fn a_broken_database_gives_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.sqlite");
        for part in 0..30 {
            std::fs::write(&file, &FILE[..FILE.len() * part / 30]).unwrap();
            let _ = read(&file);
            let mut bytes = FILE.to_vec();
            let at = bytes.len() * part / 30;
            bytes[at] ^= 0xff;
            std::fs::write(&file, &bytes).unwrap();
            let _ = read(&file);
        }
        std::fs::write(&file, b"nothing").unwrap();
        assert!(read(&file).is_err());
    }
}
