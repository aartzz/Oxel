use crate::{Problem, Rule, Settings, SettingsError, TEMPLATE, Then, line_of};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use toml_edit::{ArrayOfTables, DocumentMut, ImDocument, InlineTable, Item, Key, Table, TableLike, Value};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
type Shared = Arc<Mutex<(Settings, Vec<Problem>, Vec<async_channel::Sender<()>>)>>;

pub struct SettingsFile {
    path: PathBuf,
    state: Shared,
    edit_lock: Mutex<()>,
    watch: Mutex<(Option<RecommendedWatcher>, bool)>,
}
impl SettingsFile {
    pub fn open(path: PathBuf) -> Self {
        let state: Shared = Arc::new(Mutex::new((Settings::default(), Vec::new(), Vec::new())));
        apply(&state, load(&path));
        let (tx, rx) = mpsc::channel();
        let mut w = notify::recommended_watcher(move |r| drop(tx.send(r))).ok();
        let watching = watch_dir(&mut w, &path);
        if w.is_some() {
            let (p, st) = (path.clone(), Arc::clone(&state));
            let _ = std::thread::Builder::new().name("settings-watch".into()).spawn(move || {
                while rx.recv().is_ok() {
                    while rx.recv_timeout(Duration::from_millis(100)).is_ok() {}
                    apply(&st, load(&p));
                }
            });
        }
        Self { path, state, edit_lock: Mutex::new(()), watch: Mutex::new((w, watching)) }
    }
    pub fn current(&self) -> (Settings, Vec<Problem>) {
        let st = self.state.lock().unwrap();
        (st.0.clone(), st.1.clone())
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn changes(&self) -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        self.state.lock().unwrap().2.push(tx);
        rx
    }
    pub fn edit(&self, key: &[&str], value: impl Into<Value>) -> Result<(), SettingsError> {
        let (&leaf, parents) = key.split_last().ok_or(SettingsError::EmptyKey)?;
        self.change_doc(|doc| set_key(doc, parents, leaf, value.into()))
    }

    /// Takes a value out, so its default counts again.
    pub fn remove(&self, key: &[&str]) -> Result<(), SettingsError> {
        let (&leaf, parents) = key.split_last().ok_or(SettingsError::EmptyKey)?;
        self.change_doc(|doc| {
            let mut table: Option<&mut dyn TableLike> = Some(doc.as_table_mut());
            for parent in parents {
                table = table.and_then(|t| t.get_mut(parent)).and_then(Item::as_table_like_mut);
            }
            if let Some(table) = table {
                table.remove(leaf);
            }
            Ok(())
        })
    }

    pub fn add_rule(&self, rule: &Rule) -> Result<(), SettingsError> {
        self.change_doc(|doc| {
            match doc.entry("rules").or_insert(Item::ArrayOfTables(ArrayOfTables::new())) {
                Item::ArrayOfTables(rules) => rules.push(rule_table(rule)),
                Item::Value(Value::Array(rules)) => rules.push(rule_table(rule).into_inline_table()),
                _ => return Err(SettingsError::NotATable("rules".into())),
            }
            Ok(())
        })
    }

    /// Switches the rule at `index` on or off, counted as in the file. `None` removes it.
    pub fn change_rule(&self, index: usize, enabled: Option<bool>) -> Result<(), SettingsError> {
        self.change_doc(|doc| {
            match (doc.get_mut("rules"), enabled) {
                (Some(Item::ArrayOfTables(rules)), None) if index < rules.len() => rules.remove(index),
                (Some(Item::Value(Value::Array(rules))), None) if index < rules.len() => _ = rules.remove(index),
                (Some(Item::ArrayOfTables(rules)), Some(on)) => {
                    if let Some(rule) = rules.get_mut(index) {
                        rule.insert("enabled", Item::Value(on.into()));
                    }
                }
                (Some(Item::Value(Value::Array(rules))), Some(on)) => {
                    if let Some(rule) = rules.get_mut(index).and_then(Value::as_inline_table_mut) {
                        rule.insert("enabled", on.into());
                    }
                }
                _ => {}
            }
            Ok(())
        })
    }

    fn change_doc(
        &self,
        edit: impl FnOnce(&mut DocumentMut) -> Result<(), SettingsError>,
    ) -> Result<(), SettingsError> {
        self.change(|text, parsed| {
            let mut doc = parsed.into_mut();
            let original = doc.to_string();
            // A file with only comments keeps them on top.
            let comments = doc.is_empty().then(|| doc.trailing().as_str().unwrap_or_default().to_string());
            if comments.is_some() {
                doc.set_trailing("");
            }
            edit(&mut doc)?;
            if doc.to_string() == original && comments.is_none() {
                return Ok(text.into());
            }
            let out = match comments.filter(|c| !c.trim().is_empty()) {
                Some(comments) if !doc.is_empty() => {
                    format!("{}\n\n{}", comments.trim_end(), doc.to_string().trim_start())
                }
                Some(comments) => comments,
                None => doc.to_string(),
            };
            Ok(out)
        })
    }

    fn change(
        &self,
        edit: impl FnOnce(&str, ImDocument<&str>) -> Result<String, SettingsError>,
    ) -> Result<(), SettingsError> {
        let _guard = self.edit_lock.lock().unwrap();
        let target = resolve(&self.path);
        let text = match fs::read_to_string(&target) {
            Ok(s) => s,
            Err(e) if e.kind() == ErrorKind::NotFound => TEMPLATE.into(),
            Err(e) => return Err(e.into()),
        };
        let doc = parse(&text)?;
        let out = edit(&text, doc)?;
        if out == text {
            return Ok(());
        }
        parse(&out)?;
        let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".settings.tmp.{}.{}", std::process::id(), TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
        let res = OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| {
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, &target)
        });
        res.inspect_err(|_| drop(fs::remove_file(&tmp)))?;
        if let Ok(mut w) = self.watch.lock()
            && !w.1
        {
            w.1 = watch_dir(&mut w.0, &self.path);
        }
        apply(&self.state, Settings::parse(&out));
        Ok(())
    }
}
fn parse(text: &str) -> Result<ImDocument<&str>, SettingsError> {
    ImDocument::parse(text).map_err(|e| SettingsError::Syntax {
        line: e.span().map_or(1, |s| line_of(text, s.start)),
        message: e.message().into(),
    })
}
fn rule_table(rule: &Rule) -> Table {
    let w = &rule.when;
    let mut when = Table::new();
    let lists = [
        ("repo", &w.repo),
        ("reason", &w.reason),
        ("author", &w.author),
        ("kind", &w.kind),
        ("state", &w.state),
        ("label", &w.label),
        ("checks", &w.checks),
    ];
    for (key, values) in lists.into_iter().filter(|(_, v)| !v.is_empty()) {
        when.insert(key, Item::Value(Value::from_iter(values.iter().map(String::as_str))));
    }
    if let Some(title) = &w.title {
        when.insert("title", Item::Value(title.as_str().into()));
    }
    let then: Value = match rule.then {
        Then::Archive => "archive".into(),
        Then::Highlight => "highlight".into(),
        Then::Alert => "alert".into(),
        Then::Mute => "mute".into(),
        Then::Snooze { hours } => {
            let hours = InlineTable::from_iter([("hours", Value::from(i64::from(hours)))]);
            InlineTable::from_iter([("snooze", Value::from(hours))]).into()
        }
    };
    let mut table = Table::new();
    table.insert("name", Item::Value(rule.name.as_str().into()));
    table.insert("then", Item::Value(then));
    table.insert("when", Item::Table(when));
    table
}
fn load(p: &Path) -> (Settings, Vec<Problem>) {
    match fs::read_to_string(p) {
        Ok(t) => Settings::parse(&t),
        Err(e) if e.kind() == ErrorKind::NotFound => (Settings::default(), Vec::new()),
        Err(e) => (Settings::default(), vec![Problem { line: 1, message: format!("Could not read settings: {e}") }]),
    }
}
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        let mut cur = path.to_path_buf();
        for _ in 0..16 {
            let Ok(Some(l)) = fs::symlink_metadata(&cur)
                .and_then(|m| m.file_type().is_symlink().then(|| fs::read_link(&cur)).transpose())
            else {
                break;
            };
            cur = if l.is_absolute() { l } else { cur.parent().map_or(l.clone(), |p| p.join(&l)) };
        }
        cur
    })
}
fn watch_dir(w: &mut Option<RecommendedWatcher>, p: &Path) -> bool {
    let dir = resolve(p).parent().and_then(|d| fs::canonicalize(d).ok());
    dir.and_then(|d| w.as_mut()?.watch(&d, RecursiveMode::NonRecursive).ok()).is_some()
}
fn apply(state: &Shared, (s, p): (Settings, Vec<Problem>)) {
    let mut st = state.lock().unwrap();
    if st.0 != s || st.1 != p {
        (st.0, st.1) = (s, p);
        st.2.retain(|tx| !matches!(tx.try_send(()), Err(async_channel::TrySendError::Closed(_))));
    }
}
fn set_key(doc: &mut DocumentMut, parents: &[&str], leaf: &str, mut val: Value) -> Result<(), SettingsError> {
    let find = |t: &dyn TableLike, s: &str| {
        let alt = s.replace('_', "-");
        t.contains_key(s).then(|| s.into()).or_else(|| t.contains_key(&alt).then_some(alt))
    };
    let mut t: &mut dyn TableLike = doc.as_table_mut();
    for &seg in parents {
        let k = find(t, seg).unwrap_or_else(|| {
            t.insert(seg, Item::Table(Table::new()));
            seg.into()
        });
        t = t.get_mut(&k).unwrap().as_table_like_mut().ok_or_else(|| SettingsError::NotATable(seg.into()))?;
    }
    if let Some(Item::Value(old)) = find(t, leaf).and_then(|k| t.get_mut(&k)) {
        *val.decor_mut() = old.decor().clone();
        *old = val;
    } else {
        t.insert(leaf, Item::Value(val));
    }
    Ok(())
}

// Work on source spans. Printing the whole document would normalize line endings
// and regroup dotted keys, even in unrelated sections.
type Span = Range<usize>;

fn newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}
fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}
fn line_end(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}
fn block(text: &str, span: Span) -> Span {
    let mut start = line_start(text, span.start);
    while start > 0 {
        let prev = line_start(text, start - 1);
        if !text[prev..start].trim_start().starts_with('#') {
            break;
        }
        start = prev;
    }
    let end = line_end(text, span.end);
    start..text[..end].trim_end_matches('\r').len()
}
fn replace(text: &str, span: Span, value: &str) -> String {
    let mut out = text.to_owned();
    out.replace_range(span, value);
    out
}
fn append_line(text: &str, pos: usize, line: &str) -> String {
    let end = line_end(text, pos);
    let nl = newline(text);
    let at = text[..end].trim_end_matches('\r').len();
    replace(text, at..at, &format!("{nl}{line}"))
}
fn remove_line(text: &str, span: Span) -> String {
    let end = (line_end(text, span.end) + 1).min(text.len());
    replace(text, line_start(text, span.start)..end, "")
}
fn entries(t: &dyn TableLike) -> Vec<(&str, Span)> {
    t.iter()
        .filter_map(|(k, v)| {
            let start = t.key(k)?.span()?.start;
            let end = v
                .span()
                .or_else(|| v.as_table_like()?.get_values().iter().filter_map(|(_, v)| v.span()).max_by_key(|s| s.end))?
                .end;
            Some((k, start..end))
        })
        .collect()
}
// Dotted assignments can repeat a name, with different quoting each time.
// The previous value ends before the comma, even when it contains commas.
fn inline_slots<'a>(text: &str, parent: &'a Item) -> Vec<(&'a str, Span)> {
    let mut slots: Vec<_> = parent
        .as_table_like()
        .unwrap()
        .get_values()
        .into_iter()
        .map(|(keys, v)| (keys[0].get(), v.span().unwrap()))
        .collect();
    slots.sort_by_key(|(_, s)| s.start);
    let mut prev = parent.span().unwrap().start + 1;
    for (_, span) in &mut slots {
        span.start -= text[prev..span.start].trim_start_matches([' ', '\t', ',']).len();
        prev = span.end;
    }
    slots
}
fn explicit(item: &Item) -> bool {
    item.as_table().is_some_and(|t| !t.is_dotted())
}
fn add_field(text: &str, parent: &Item, field: &str) -> String {
    let t = parent.as_table_like().unwrap();
    if parent.is_inline_table() {
        if let Some((_, last)) = entries(t).iter().max_by_key(|(_, s)| s.end) {
            return replace(text, last.end..last.end, &format!(", {field}"));
        }
        let at = parent.span().unwrap().start + 1;
        return replace(text, at..at, &format!(" {field}"));
    }
    if let Some(span) = parent.span() {
        return append_line(text, span.end, field);
    }
    let end = t.get_values().iter().filter_map(|(_, v)| v.span()).map(|s| s.end).max().unwrap_or(0);
    append_line(text, end, field)
}
impl SettingsFile {
    pub fn save_search(&self, name: &str, query: &str) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let field = format!("{} = {}", Key::new(name), Value::from(query));
            let Some(parent) = doc.get("searches") else {
                let nl = newline(text);
                let lead = if text.is_empty() {
                    String::new()
                } else if text.ends_with('\n') {
                    nl.into()
                } else {
                    nl.repeat(2)
                };
                return Ok(format!("{text}{lead}[searches]{nl}{field}{nl}"));
            };
            let t = parent.as_table_like().ok_or_else(|| SettingsError::NotATable("searches".into()))?;
            if let Some(entry) = t.get(name) {
                let old = if let Some(table) = entry.as_table_like() {
                    let Some(old) = table.get("query") else {
                        return Ok(add_field(
                            text,
                            entry,
                            &format!("{}query = {}", prefix(text, parent, name), Value::from(query)),
                        ));
                    };
                    old
                } else {
                    entry
                };
                return Ok(if old.as_str() == Some(query) {
                    text.into()
                } else {
                    replace(text, old.span().unwrap(), &Value::from(query).to_string())
                });
            }
            if parent.as_table().is_some_and(|t| t.is_implicit() && !t.is_dotted()) {
                let at = block(text, entries(t)[0].1.clone()).start;
                let nl = newline(text);
                return Ok(replace(text, at..at, &format!("[searches]{nl}{field}{nl}{nl}")));
            }
            let root = if t.is_dotted() { "searches." } else { "" };
            Ok(add_field(text, parent, &format!("{root}{field}")))
        })
    }

    pub fn rename_search(&self, from: &str, to: &str) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let Some(t) =
                doc.get("searches").and_then(Item::as_table_like).filter(|t| t.contains_key(from) && from != to)
            else {
                return Ok(text.into());
            };
            if t.contains_key(to) {
                return Err(SettingsError::NameTaken(to.into()));
            }
            let mut out = text.to_owned();
            let new = Key::new(to).to_string();
            let entry = t.get(from).unwrap();
            if let Some(fields) = entry.as_table_like().filter(|v| v.is_dotted()) {
                // Each spelling of a dotted key may use different quotes.
                let mut spans = Vec::new();
                let assignments = if doc["searches"].is_inline_table() {
                    inline_slots(text, &doc["searches"])
                        .into_iter()
                        .filter_map(|(k, s)| (k == from).then_some(s))
                        .collect()
                } else {
                    fields
                        .get_values()
                        .into_iter()
                        .filter_map(|(_, v)| v.span())
                        .map(|s| line_start(text, s.start)..s.end)
                        .collect::<Vec<_>>()
                };
                for span in assignments {
                    let start = span.start;
                    let line = parse(&text[start..span.end])?;
                    let table = if t.is_dotted() { line["searches"].as_table_like().unwrap() } else { line.as_table() };
                    let key = table.key(from).unwrap().span().unwrap();
                    spans.push(start + key.start..start + key.end);
                }
                spans.sort_by_key(|r| r.start);
                for span in spans.into_iter().rev() {
                    out.replace_range(span, &new);
                }
            } else {
                out.replace_range(t.key(from).unwrap().span().unwrap(), &new);
            }
            Ok(out)
        })
    }

    pub fn style_search(
        &self,
        name: &str,
        icon: Option<&str>,
        color: Option<&str>,
        alert: Option<bool>,
    ) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let Some(parent) = doc.get("searches") else { return Ok(text.into()) };
            let Some(entry) = parent.get(name) else { return Ok(text.into()) };
            let mut fields = Vec::new();
            for (key, value) in [("icon", icon), ("color", color)] {
                if let Some(value) = value {
                    fields.push((key, (!value.is_empty()).then(|| Value::from(value))));
                }
            }
            if let Some(on) = alert {
                fields.push(("alert", on.then(|| Value::from(true))));
            }
            fields.retain(|(k, v)| match (entry.get(k), v) {
                (None, None) => false,
                (Some(old), Some(val)) => {
                    old.as_str() != val.as_str() || old.as_bool() != val.as_bool() || !(old.is_str() || old.is_bool())
                }
                _ => true,
            });
            if fields.is_empty() {
                return Ok(text.into());
            }
            if entry.is_str() {
                let span = entry.span().unwrap();
                let mut value = format!("{{ query = {}", &text[span.clone()]);
                for (k, v) in fields {
                    if let Some(v) = v {
                        value.push_str(&format!(", {k} = {v}"));
                    }
                }
                return Ok(replace(text, span, &format!("{value} }}")));
            }
            let Some(t) = entry.as_table_like() else { return Err(SettingsError::NotATable(name.into())) };
            if entry.is_inline_table()
                && !t.is_dotted()
                && t.get("query").is_some_and(Item::is_str)
                && t.iter().all(|(k, _)| k == "query" || fields.iter().any(|(key, _)| *key == k))
                && fields.iter().all(|(_, v)| v.is_none())
            {
                return Ok(replace(text, entry.span().unwrap(), &text[t.get("query").unwrap().span().unwrap()]));
            }
            // Recompute offsets after each insertion or removal.
            let mut out = text.to_owned();
            for (k, v) in fields {
                let parsed = parse(&out)?;
                let parent = &parsed["searches"];
                let entry = &parent[name];
                out = match v {
                    None if parent.is_inline_table() && t.is_dotted() => {
                        let end = entry[k].span().unwrap().end;
                        remove_inline(&out, parent, |_, r| r.end == end)
                    }
                    None => remove_field(&out, entry, k),
                    Some(val) => match entry.get(k) {
                        Some(old) => replace(&out, old.span().unwrap(), &val.to_string()),
                        None => add_field(&out, entry, &format!("{}{k} = {val}", prefix(&out, parent, name))),
                    },
                };
            }
            Ok(out)
        })
    }

    pub fn move_search(&self, name: &str, before: Option<&str>) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let Some(parent) = doc.get("searches").filter(|v| v.is_table_like()) else { return Ok(text.into()) };
            let t = parent.as_table_like().unwrap();
            let Some(entry) = t.get(name) else { return Ok(text.into()) };
            let mut slots = entries(t);
            let Some(from) = slots.iter().position(|(k, _)| *k == name) else { return Ok(text.into()) };
            let mut to = match before {
                Some(key) => match slots.iter().position(|(k, _)| *k == key) {
                    Some(i) => i,
                    None => return Ok(text.into()),
                },
                None => slots.len(),
            };
            let split = slots.iter().position(|(k, _)| explicit(t.get(k).unwrap())).unwrap_or(slots.len());
            to = if explicit(entry) { to.max(split) } else { to.min(split) };
            if to > from {
                to -= 1
            }
            if to == from {
                return Ok(text.into());
            }
            // Leave blank lines and inline separators in their original slots.
            let mut order: Vec<_> = slots.iter().map(|(k, _)| *k).collect();
            let moved = order.remove(from);
            order.insert(to, moved);
            if parent.is_inline_table() {
                slots = inline_slots(text, parent);
            } else {
                slots = t
                    .iter()
                    .flat_map(|(k, v)| {
                        let spans = if let Some(fields) = v.as_table_like().filter(|f| f.is_dotted()) {
                            field_blocks(text, fields)
                        } else {
                            v.span().map(|s| block(text, s)).into_iter().collect()
                        };
                        spans.into_iter().map(move |s| (k, s))
                    })
                    .collect();
                slots.sort_by_key(|(_, r)| r.start);
            }
            let ranks: std::collections::HashMap<_, _> = order.into_iter().enumerate().map(|(i, k)| (k, i)).collect();
            let mut values = slots.clone();
            values.sort_by_key(|(k, _)| ranks[k]);
            let values = values.into_iter().map(|(_, r)| &text[r]);
            let mut out = text.to_owned();
            for ((_, span), value) in slots.into_iter().zip(values).rev() {
                out.replace_range(span, value);
            }
            Ok(out)
        })
    }

    pub fn remove_search(&self, name: &str) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let Some(parent) = doc.get("searches").filter(|v| v.is_table_like()) else { return Ok(text.into()) };
            Ok(remove_field(text, parent, name))
        })
    }
}
fn prefix(text: &str, parent: &Item, name: &str) -> String {
    let t = parent.as_table_like().unwrap();
    if !t.get(name).and_then(Item::as_table_like).is_some_and(|v| v.is_dotted()) {
        return String::new();
    }
    let root = if t.is_dotted() { "searches." } else { "" };
    format!("{root}{}.", &text[t.key(name).unwrap().span().unwrap()])
}

fn field_blocks(text: &str, fields: &dyn TableLike) -> Vec<Span> {
    fields.get_values().into_iter().filter_map(|(_, v)| v.span()).map(|s| block(text, s)).collect()
}

fn remove_field(text: &str, parent: &Item, name: &str) -> String {
    if parent.is_inline_table() {
        return remove_inline(text, parent, |k, _| k == name);
    }
    let Some(entry) = parent.get(name) else { return text.into() };
    if let Some(fields) = entry.as_table_like().filter(|f| f.is_dotted()) {
        let mut spans = field_blocks(text, fields);
        spans.sort_by_key(|r| r.start);
        return spans.into_iter().rev().fold(text.to_owned(), |s, r| remove_line(&s, r));
    }
    entry.span().map_or_else(|| text.into(), |span| remove_line(text, block(text, span)))
}

fn remove_inline(text: &str, parent: &Item, remove: impl Fn(&str, &Span) -> bool) -> String {
    let slots = inline_slots(text, parent);
    let Some((_, first)) = slots.first() else { return text.into() };
    let mut out = text[..first.start].to_owned();
    let mut prev = first.start;
    let mut kept = false;
    for (k, r) in slots {
        if !remove(k, &r) {
            if kept {
                out.push_str(&text[prev..r.start]);
            }
            out.push_str(&text[r.clone()]);
            kept = true;
        }
        prev = r.end;
    }
    out.push_str(&text[prev..]);
    out
}
