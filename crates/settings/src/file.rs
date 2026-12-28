use crate::{Problem, Rule, Settings, SettingsError, TEMPLATE, Then, line_of};
use notify::{
    EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};
use std::collections::BTreeMap;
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
        // Only a wake-up is needed. The worker reads the latest file after the burst.
        let (tx, rx) = mpsc::sync_channel(1);
        let mut w = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.map_or(true, |event| should_reload(event.kind)) {
                let _ = tx.try_send(());
            }
        })
        .ok();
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
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.0.clone(), st.1.clone())
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn changes(&self) -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        self.state.lock().unwrap_or_else(|e| e.into_inner()).2.push(tx);
        rx
    }
    pub fn edit(&self, key: &[&str], value: impl Into<Value>) -> Result<(), SettingsError> {
        let (&leaf, parents) = key.split_last().ok_or(SettingsError::EmptyKey)?;
        self.change_doc(|doc| set_key(doc, parents, leaf, value.into()))
    }

    /// Takes a value out, so its default counts again. Removes any empty parent tables left behind
    /// unless they carry a comment.
    pub fn remove(&self, key: &[&str]) -> Result<(), SettingsError> {
        let (&leaf, parents) = key.split_last().ok_or(SettingsError::EmptyKey)?;
        self.change_doc(|doc| {
            let find = |t: &dyn TableLike, s: &str| {
                let alt = s.replace('_', "-");
                t.contains_key(s).then(|| s.to_string()).or_else(|| t.contains_key(&alt).then_some(alt))
            };
            let mut resolved: Vec<String> = Vec::with_capacity(parents.len());
            let mut table: Option<&mut dyn TableLike> = Some(doc.as_table_mut());
            for &parent in parents {
                let Some(t) = table else { break };
                let Some(k) = find(t, parent) else {
                    table = None;
                    break;
                };
                resolved.push(k.clone());
                table = t.get_mut(&k).and_then(Item::as_table_like_mut);
            }
            if let Some(t) = table
                && let Some(k) = find(t, leaf)
            {
                t.remove(&k);
            }
            // Prune empty parent tables from deepest up, keeping any table that has a comment.
            for depth in (0..resolved.len()).rev() {
                let mut parent_table: Option<&mut dyn TableLike> = Some(doc.as_table_mut());
                for seg in &resolved[..depth] {
                    parent_table = parent_table.and_then(|t| t.get_mut(seg)).and_then(Item::as_table_like_mut);
                }
                let Some(parent_table) = parent_table else { continue };
                let child_key = &resolved[depth];
                let should_prune = match parent_table.get(child_key) {
                    Some(Item::Table(t)) => {
                        t.is_empty()
                            && !t.decor().prefix().and_then(|r| r.as_str()).is_some_and(|s| s.contains('#'))
                            && !t.decor().suffix().and_then(|r| r.as_str()).is_some_and(|s| s.contains('#'))
                    }
                    _ => false,
                };
                if should_prune {
                    parent_table.remove(child_key);
                } else {
                    break;
                }
            }
            Ok(())
        })
    }

    /// Line number (1-based) of each entry in `[keys]` in the settings file on disk.
    pub fn key_lines(&self) -> BTreeMap<String, usize> {
        fs::read_to_string(resolve(&self.path)).map(|t| crate::key_lines(&t)).unwrap_or_default()
    }

    /// Removes and sets entries in `[keys]` in one atomic write, keeping comments and order.
    pub fn edit_keys(&self, remove: &[&str], set: &[(&str, &str)]) -> Result<(), SettingsError> {
        self.change_doc(|doc| {
            if let Some(table) = doc.get_mut("keys").and_then(Item::as_table_like_mut) {
                for &k in remove {
                    table.remove(k);
                }
            }
            for &(k, v) in set {
                set_key(doc, &["keys"], k, Value::from(v))?;
            }
            Ok(())
        })
    }

    /// Applies imported `(path, value)` pairs in one atomic write, keeping comments and order.
    pub fn apply_import(&self, edits: &[(Vec<String>, Value)]) -> Result<(), SettingsError> {
        if edits.is_empty() {
            return Ok(());
        }
        self.change_doc(|doc| {
            for (path, val) in edits {
                let refs: Vec<&str> = path.iter().map(String::as_str).collect();
                let (&leaf, parents) = refs.split_last().ok_or(SettingsError::EmptyKey)?;
                set_key(doc, parents, leaf, val.clone())?;
            }
            Ok(())
        })
    }

    pub fn add_rule(&self, rule: &Rule) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let table = rule_table(rule);
            let nl = newline(text);
            if let Some(array) = doc.get("rules").and_then(Item::as_array) {
                let at = array
                    .iter()
                    .last()
                    .and_then(Value::span)
                    .map(|s| s.end)
                    .or_else(|| array.span().map(|s| s.start + 1))
                    .ok_or(SettingsError::RuleChanged)?;
                if !array.is_empty() && inline_tail(text, at).end > at {
                    let comma = if text[at..].trim_start().starts_with(',') { "" } else { "," };
                    let out = append_line(text, at, &table.into_inline_table().to_string());
                    return Ok(replace(&out, at..at, comma));
                }
                let sep = if array.is_empty() { "" } else { ", " };
                return Ok(replace(text, at..at, &format!("{sep}{}", table.into_inline_table())));
            }
            if doc.get("rules").is_some_and(|v| !v.is_array_of_tables()) {
                return Err(SettingsError::NotATable("rules".into()));
            }
            let mut rules = ArrayOfTables::new();
            rules.push(table);
            let mut new = DocumentMut::new();
            new.insert("rules", Item::ArrayOfTables(rules));
            let mut sep = if text.is_empty() || text.ends_with(nl) { String::new() } else { nl.to_owned() };
            if text.lines().last().is_some_and(|s| s.trim_start().starts_with('#')) {
                sep.push_str(nl)
            }
            Ok(format!("{text}{sep}{}", new.to_string().replace('\n', nl)))
        })
    }

    pub fn set_rule_enabled(&self, index: usize, expected: &Rule, on: bool) -> Result<(), SettingsError> {
        self.replace_rule(index, expected, &Rule { enabled: on, ..expected.clone() })
    }

    /// Writes only what differs, so comments and unknown keys stay.
    pub fn replace_rule(&self, index: usize, expected: &Rule, new: &Rule) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let (raw, _) = locate(text, &doc, index, expected)?;
            let (old, mut next) = (rule_table(expected), rule_table(new));
            if expected.enabled != new.enabled {
                next.insert("enabled", Item::Value(new.enabled.into()));
            }
            let mut doc = doc.into_mut();
            let rule = doc["rules"].get_mut(raw).and_then(Item::as_table_like_mut).ok_or(SettingsError::RuleChanged)?;
            write_changed(rule, &old, &next, &["name", "enabled", "then"]);
            if expected.when != new.when {
                let (Some(old), Some(next)) = (old["when"].as_table(), next["when"].as_table()) else {
                    return Err(SettingsError::RuleChanged);
                };
                if rule.get("when").and_then(Item::as_table_like).is_none() {
                    rule.insert("when", Item::Value(InlineTable::new().into()));
                }
                if let Some(when) = rule.get_mut("when").and_then(Item::as_table_like_mut) {
                    write_changed(
                        when,
                        old,
                        next,
                        &["repo", "reason", "author", "kind", "state", "label", "checks", "title"],
                    );
                }
            }
            // Writing the document again ends every line with a plain `\n`.
            Ok(doc.to_string().replace("\r\n", "\n").replace('\n', newline(text)))
        })
    }

    pub fn remove_rule(&self, index: usize, expected: &Rule) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let (raw, _) = locate(text, &doc, index, expected)?;
            let rules = &doc["rules"];
            let mut span = rule_span(text, &rules[raw])?;
            if !rules.is_array() {
                return Ok(remove_line(text, span));
            }
            let after = &text[span.end..];
            if text[line_start(text, span.start)..span.start].trim().is_empty()
                && matches!(
                    text[span.end..line_end(text, span.end)].split('#').next().unwrap_or_default().trim(),
                    "" | ","
                )
            {
                return Ok(remove_line(text, span));
            }
            if after.trim_start().starts_with(',') {
                span.end += after.len() - after.trim_start().len() + 1;
                if text[span.end..].starts_with(' ') {
                    span.end += 1
                }
            } else if raw > 0 {
                let comma = text[..span.start].rfind(',').ok_or(SettingsError::RuleChanged)?;
                if text[comma + 1..span.start].trim().is_empty() {
                    span.start = comma
                }
            }
            Ok(replace(text, span, ""))
        })
    }

    pub fn move_rule(&self, index: usize, expected: &Rule, before: Option<usize>) -> Result<(), SettingsError> {
        self.change(|text, doc| {
            let (_, slots) = locate(text, &doc, index, expected)?;
            let to = before.unwrap_or(slots.len());
            if to > slots.len() {
                return Err(SettingsError::RuleChanged);
            }
            let tails: Vec<_> = slots
                .iter()
                .map(|s| if doc["rules"].is_array() { inline_tail(text, s.end) } else { s.end..s.end })
                .collect();
            let mut values: Vec<_> =
                slots.iter().zip(&tails).map(|(s, t)| (&text[s.clone()], &text[t.clone()])).collect();
            let moved = values.remove(index);
            values.insert(if to > index { to - 1 } else { to }, moved);
            let mut out = text.to_owned();
            for ((span, tail), (value, comment)) in slots.into_iter().zip(tails).zip(values).rev() {
                out.replace_range(tail, comment);
                out.replace_range(span, value)
            }
            Ok(out)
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
        let _guard = self.edit_lock.lock().unwrap_or_else(|e| e.into_inner());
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
        let (tmp, mut file) = loop {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = dir.join(format!(".settings.tmp.{}.{seq}", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&tmp) {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        let written = file.write_all(out.as_bytes()).and_then(|_| file.sync_all());
        drop(file);
        let res = written.and_then(|_| fs::rename(&tmp, &target));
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
fn write_changed(into: &mut dyn TableLike, old: &Table, new: &Table, keys: &[&str]) {
    let text = |t: &Table, key: &str| t.get(key).map(|v| v.to_string());
    for &key in keys.iter().filter(|key| text(old, key) != text(new, key)) {
        let Some(mut value) = new.get(key).and_then(Item::as_value).cloned() else {
            into.remove(key);
            continue;
        };
        value.decor_mut().clear();
        match into.get_mut(key).and_then(Item::as_value_mut) {
            Some(there) => rewrite(there, value),
            None => {
                into.insert(key, Item::Value(value));
            }
        }
    }
}

/// Puts a value in the place of another and leaves the spaces and comments around it, also inside lists.
fn rewrite(there: &mut Value, mut value: Value) {
    match (&mut *there, &value) {
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            old.iter_mut().zip(new.iter()).filter(|(a, b)| a.as_str() != b.as_str()).for_each(|(a, b)| {
                let mut b = b.clone();
                b.decor_mut().clear();
                rewrite(a, b);
            });
        }
        // One pattern can stand without a list.
        (Value::String(_), Value::Array(new)) if new.len() == 1 => {
            if let Some(mut one) = new.get(0).cloned() {
                one.decor_mut().clear();
                rewrite(there, one);
            }
        }
        (Value::InlineTable(old), Value::InlineTable(new))
            if old.len() == new.len() && new.iter().all(|(key, _)| old.contains_key(key)) =>
        {
            for (key, new) in new.iter() {
                if let Some(old) = old.get_mut(key) {
                    let mut new = new.clone();
                    new.decor_mut().clear();
                    rewrite(old, new);
                }
            }
        }
        _ => {
            *value.decor_mut() = there.decor().clone();
            *there = value;
        }
    }
}

// Count only entries the settings reader can show. Invalid entries keep their slots.
fn locate(
    text: &str,
    doc: &ImDocument<&str>,
    index: usize,
    expected: &Rule,
) -> Result<(usize, Vec<Span>), SettingsError> {
    let mut ctx = crate::Ctx { text, problems: Vec::new() };
    let rules = doc.get("rules").ok_or(SettingsError::RuleChanged)?;
    let mut slots = Vec::new();
    let mut found = None;
    for (raw, item) in (0usize..).map_while(|i| rules.get(i).map(|item| (i, item))) {
        let Some(rule) = item.as_table_like().and_then(|t| ctx.rule(t, item.span(), raw)) else { continue };
        if slots.len() == index && &rule == expected {
            found = Some(raw)
        }
        slots.push(rule_span(text, item)?);
    }
    Ok((found.ok_or(SettingsError::RuleChanged)?, slots))
}

// Move end comments with their values, but keep the array commas in place.
fn inline_tail(text: &str, at: usize) -> Span {
    let end = text[..line_end(text, at)].trim_end_matches('\r').len();
    let rest = &text[at..end];
    let start = if rest.trim_start().starts_with(',') { at + rest.find(',').unwrap_or_default() + 1 } else { at };
    if text[start..end].trim_start().starts_with('#') { start..end } else { at..at }
}

fn rule_span(text: &str, item: &Item) -> Result<Span, SettingsError> {
    let mut span = item.span().ok_or(SettingsError::RuleChanged)?;
    if item.is_inline_table() {
        if text[line_start(text, span.start)..span.start].trim().is_empty() {
            let start = block(text, span.clone()).start;
            if start < line_start(text, span.start) {
                span.start = start
            }
        }
        return Ok(span);
    }
    if let Some(table) = item.as_table() {
        for (_, child) in table.iter().filter(|(_, v)| explicit(v)) {
            if let Some(s) = child.span() {
                span.end = span.end.max(s.end)
            }
        }
    }
    Ok(block(text, span))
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
        Then::Group(ref group) => InlineTable::from_iter([("group", Value::from(group.as_str()))]).into(),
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
    if !rule.name.is_empty() {
        table.insert("name", Item::Value(rule.name.as_str().into()));
    }
    if !rule.enabled {
        table.insert("enabled", Item::Value(false.into()));
    }
    table.insert("then", Item::Value(then));
    table.insert("when", Item::Table(when));
    table
}
fn should_reload(kind: EventKind) -> bool {
    // Linux reports the open performed by load() itself. Reacting to it
    // schedules another read every 100 ms, even with no edits.
    !kind.is_access() || matches!(kind, EventKind::Access(AccessKind::Close(AccessMode::Write)))
}

#[test]
fn reading_settings_does_not_schedule_another_read() {
    use notify::event::{ModifyKind, RenameMode};
    for access in [AccessKind::Open(AccessMode::Any), AccessKind::Read, AccessKind::Close(AccessMode::Read)] {
        assert!(!should_reload(EventKind::Access(access)));
    }
    assert!(should_reload(EventKind::Access(AccessKind::Close(AccessMode::Write))));
    assert!(should_reload(EventKind::Modify(ModifyKind::Name(RenameMode::To))));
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
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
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
                    let span = old.span().ok_or_else(|| SettingsError::NotATable(name.into()))?;
                    replace(text, span, &Value::from(query).to_string())
                });
            }
            if parent.as_table().is_some_and(|t| t.is_implicit() && !t.is_dotted()) {
                let slots = entries(t);
                if let Some((_, first)) = slots.first() {
                    let at = block(text, first.clone()).start;
                    let nl = newline(text);
                    return Ok(replace(text, at..at, &format!("[searches]{nl}{field}{nl}{nl}")));
                }
                let nl = newline(text);
                let lead = if text.is_empty() || text.ends_with("\n\n") || text.ends_with("\r\n\r\n") {
                    String::new()
                } else if text.ends_with('\n') {
                    nl.into()
                } else {
                    nl.repeat(2)
                };
                return Ok(format!("{text}{lead}[searches]{nl}{field}{nl}"));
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
                let entry_span = entry.span().ok_or_else(|| SettingsError::NotATable(name.into()))?;
                let query_span =
                    t.get("query").and_then(Item::span).ok_or_else(|| SettingsError::NotATable(name.into()))?;
                return Ok(replace(text, entry_span, &text[query_span]));
            }
            // Recompute offsets after each insertion or removal.
            let mut out = text.to_owned();
            for (k, v) in fields {
                let parsed = parse(&out)?;
                let parent = &parsed["searches"];
                let entry = &parent[name];
                out = match v {
                    None if parent.is_inline_table() && t.is_dotted() => {
                        let end =
                            entry.get(k).and_then(Item::span).ok_or_else(|| SettingsError::NotATable(k.into()))?.end;
                        remove_inline(&out, parent, |_, r| r.end == end)
                    }
                    None => remove_field(&out, entry, k),
                    Some(val) => match entry.get(k) {
                        Some(old) => {
                            let span = old.span().ok_or_else(|| SettingsError::NotATable(k.into()))?;
                            replace(&out, span, &val.to_string())
                        }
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
