//! Pure rules for keyboard shortcuts: formatting, parsing, search, reserved keys,
//! context overlap, and conflict detection.

use std::collections::{BTreeMap, HashSet};

/// One currently active binding used for conflict checking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveBinding {
    pub action: String,
    pub name: String,
    pub contexts: Vec<Option<String>>,
    pub keys: String,
    pub editable: bool,
}

/// Kind of keystroke collision between two chords.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collision {
    /// Identical shortcut (same single key or same two-key chord).
    Same,
    /// One shortcut is the first key of the other's two-key chord.
    Prefix,
}

/// A conflict between a candidate shortcut and an existing active binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict<'a> {
    pub existing: &'a ActiveBinding,
    pub kind: Collision,
}

impl Conflict<'_> {
    pub fn message(&self, candidate: &str) -> String {
        let shown = format_chord(candidate);
        match self.kind {
            Collision::Same => format!("{shown} is already used by {}.", self.existing.name),
            Collision::Prefix => {
                format!("{shown} conflicts with {} ({}).", self.existing.name, format_chord(&self.existing.keys))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Modifiers {
    ctrl: bool,
    alt: bool,
    shift: bool,
    cmd: bool,
}

impl Modifiers {
    fn has_command(&self) -> bool {
        self.ctrl || self.alt || self.cmd
    }
}

fn parse_stroke(raw: &str) -> Result<(Modifiers, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty shortcut.".into());
    }
    // Support macOS glyph notation such as "⌘K", "⇧⌘P", "⌃⌥G".
    if trimmed.chars().any(|c| matches!(c, '⌘' | '⌃' | '⌥' | '⇧' | '↩' | '⎋' | '⌫' | '⌦' | '⇥' | '↑' | '↓' | '←' | '→'))
    {
        let mut mods = Modifiers::default();
        let mut rest = String::new();
        for ch in trimmed.chars() {
            match ch {
                '⌘' => mods.cmd = true,
                '⌃' => mods.ctrl = true,
                '⌥' => mods.alt = true,
                '⇧' => mods.shift = true,
                ' ' | '+' | '-' => {}
                _ => rest.push(ch),
            }
        }
        let key = canonical_key(&rest)?;
        return Ok((mods, key));
    }

    // Support canonical hyphenated ("cmd-shift-p") or plus-separated ("Cmd+Shift+P").
    let parts: Vec<&str> = if trimmed == "-" || trimmed == "+" {
        vec![trimmed]
    } else if trimmed.ends_with("--") {
        let mut v: Vec<&str> = trimmed[..trimmed.len() - 1].split('-').filter(|s| !s.is_empty()).collect();
        v.push("-");
        v
    } else if trimmed.contains('-') {
        trimmed.split('-').collect()
    } else if trimmed.contains('+') {
        trimmed.split('+').collect()
    } else {
        vec![trimmed]
    };
    if parts.is_empty() {
        return Err("Empty shortcut.".into());
    }
    let (&key_part, mod_parts) = parts.split_last().unwrap();
    let mut mods = Modifiers::default();
    for m in mod_parts {
        match m.trim().to_ascii_lowercase().as_str() {
            "cmd" | "command" | "super" | "meta" | "platform" => mods.cmd = true,
            "ctrl" | "control" => mods.ctrl = true,
            "alt" | "opt" | "option" => mods.alt = true,
            "shift" => mods.shift = true,
            other => return Err(format!("Unknown modifier \"{other}\".")),
        }
    }
    let key = canonical_key(key_part)?;
    Ok((mods, key))
}

fn canonical_key(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Missing key.".into());
    }
    let mapped = match trimmed.to_ascii_lowercase().as_str() {
        "↩" | "return" | "enter" => "enter",
        "⎋" | "esc" | "escape" => "escape",
        "⌫" | "backspace" => "backspace",
        "⌦" | "delete" | "del" => "delete",
        "⇥" | "tab" => "tab",
        "space" | "␣" => "space",
        "↑" | "up" => "up",
        "↓" | "down" => "down",
        "←" | "left" => "left",
        "→" | "right" => "right",
        "pageup" | "pgup" => "pageup",
        "pagedown" | "pgdn" => "pagedown",
        "home" => "home",
        "end" => "end",
        other if other.chars().count() == 1 => return Ok(other.to_string()),
        other if other.starts_with('f') && other[1..].parse::<u8>().is_ok_and(|n| (1..=20).contains(&n)) => {
            return Ok(other.to_string());
        }
        other => return Err(format!("Unknown key \"{other}\".")),
    };
    Ok(mapped.to_string())
}

fn format_stroke_canonical(mods: Modifiers, key: &str) -> String {
    let mut out = Vec::new();
    if mods.ctrl {
        out.push("ctrl");
    }
    if mods.alt {
        out.push("alt");
    }
    if mods.shift {
        out.push("shift");
    }
    if mods.cmd {
        out.push("cmd");
    }
    out.push(key);
    out.join("-")
}

fn format_stroke_display(mods: Modifiers, key: &str) -> String {
    let mut out = String::new();
    if !cfg!(target_os = "macos") {
        return format_stroke_words(mods, key);
    }
    if mods.ctrl {
        out.push('⌃');
    }
    if mods.alt {
        out.push('⌥');
    }
    if mods.shift {
        out.push('⇧');
    }
    if mods.cmd {
        out.push('⌘');
    }
    match key {
        "enter" => out.push('↩'),
        "escape" => out.push('⎋'),
        "backspace" => out.push('⌫'),
        "delete" => out.push('⌦'),
        "tab" => out.push('⇥'),
        "space" => out.push_str("Space"),
        "up" => out.push('↑'),
        "down" => out.push('↓'),
        "left" => out.push('←'),
        "right" => out.push('→'),
        "pageup" => out.push_str("PgUp"),
        "pagedown" => out.push_str("PgDn"),
        "home" => out.push_str("Home"),
        "end" => out.push_str("End"),
        other => out.push_str(&other.to_ascii_uppercase()),
    }
    out
}

/// `Ctrl+Shift+K`, as Linux and Windows write it.
fn format_stroke_words(mods: Modifiers, key: &str) -> String {
    let mut words: Vec<String> = [(mods.ctrl, "Ctrl"), (mods.cmd, "Super"), (mods.alt, "Alt"), (mods.shift, "Shift")]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, word)| word.into())
        .collect();
    let mut letters = key.chars();
    words.push(match (key, letters.next()) {
        ("escape", _) => "Esc".into(),
        ("pageup", _) => "PgUp".into(),
        ("pagedown", _) => "PgDn".into(),
        (_, Some(first)) => first.to_uppercase().chain(letters).collect(),
        (_, None) => String::new(),
    });
    words.join("+")
}

/// The shortcuts in the code are a Mac's. Elsewhere Ctrl does what Command does there, and the few that already
/// have both get Alt.
pub fn for_this_system(keys: &'static str) -> &'static str {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex},
    };
    if cfg!(target_os = "macos") || !keys.contains("cmd") {
        return keys;
    }
    // Pages ask again and again, and each text is made only once.
    static MADE: LazyLock<Mutex<HashMap<&'static str, &'static str>>> = LazyLock::new(Mutex::default);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    made.entry(keys).or_insert_with(|| Box::leak(with_ctrl(keys).into_boxed_str()))
}

pub fn with_ctrl(keys: &str) -> String {
    let stroke = |stroke: &str| {
        let mut parts: Vec<&str> = stroke.split('-').collect();
        let both = parts.contains(&"ctrl");
        for part in &mut parts {
            *part = match *part {
                "cmd" if both => "alt",
                "cmd" => "ctrl",
                part => part,
            };
        }
        parts.join("-")
    };
    keys.split(' ').map(stroke).collect::<Vec<_>>().join(" ")
}

/// Parses canonical (`"cmd-k"`, `"g n"`) or display (`"⌘K"`, `"⇧⌘P"`, `"G N"`) text
/// into canonical GPUI keystroke syntax. Supports 1- or 2-key chords.
pub fn parse_chord(input: &str) -> Result<String, String> {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    if tokens.is_empty() {
        return Err("Empty shortcut.".into());
    }
    if tokens.len() > 2 {
        return Err("Shortcuts can have at most two keys in a chord.".into());
    }
    let mut parts = Vec::with_capacity(tokens.len());
    for token in tokens {
        let (mods, key) = parse_stroke(token)?;
        parts.push(format_stroke_canonical(mods, &key));
    }
    Ok(parts.join(" "))
}

/// Formats a canonical or display chord into macOS display glyphs (`"⌘K"`, `"G N"`).
pub fn format_chord(chord: &str) -> String {
    chord
        .split_whitespace()
        .map(|tok| match parse_stroke(tok) {
            Ok((mods, key)) => format_stroke_display(mods, &key),
            Err(_) => tok.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Normalizes a chord string for comparison; falls back to lowercased trimmed input.
pub fn normalize_chord(chord: &str) -> String {
    parse_chord(chord).unwrap_or_else(|_| chord.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase())
}

/// True when the first key of `chord` has no Command, Control or Option modifier.
/// Plain keys must stay inactive while typing in text fields.
pub fn is_plain_key(chord: &str) -> bool {
    let Some(first) = chord.split_whitespace().next() else { return false };
    parse_stroke(first).is_ok_and(|(mods, _)| !mods.has_command())
}

/// Ensures plain keys cannot fire inside `Input` fields.
pub fn guard_plain_context(context: Option<&str>, chord: &str) -> Option<String> {
    if !is_plain_key(chord) {
        return context.map(String::from);
    }
    match context {
        None => Some("Oxel && !Input".into()),
        Some(ctx) if ctx.contains("!Input") || ctx.contains("Input") || ctx == "InboxList" => Some(ctx.into()),
        Some(ctx) => Some(format!("{ctx} && !Input")),
    }
}

/// Refuses shortcuts reserved by macOS or the system menus, explaining why.
pub fn reserved_reason(chord: &str) -> Option<&'static str> {
    let norm = normalize_chord(chord);
    let first = norm.split_whitespace().next()?;
    if !cfg!(target_os = "macos") {
        return match first {
            "alt-f4" => Some("Alt+F4 closes the window."),
            "alt-tab" | "alt-shift-tab" => Some("Alt+Tab switches between apps."),
            _ => None,
        };
    }
    match first {
        "cmd-q" => Some("⌘Q is reserved by macOS to quit the app."),
        "cmd-h" => Some("⌘H is reserved by macOS to hide the app."),
        "alt-cmd-h" => Some("⌥⌘H is reserved by macOS to hide other apps."),
        "cmd-tab" => Some("⌘⇥ is reserved by macOS to switch apps."),
        "shift-cmd-tab" => Some("⇧⌘⇥ is reserved by macOS to switch apps."),
        "cmd-space" => Some("⌘Space is reserved by macOS for Spotlight."),
        "cmd-`" => Some("⌘` is reserved by macOS to switch windows."),
        _ => None,
    }
}

/// Checks whether two shortcuts collide (identical or chord prefix).
pub fn keys_collide(a: &str, b: &str) -> Option<Collision> {
    let a = normalize_chord(a);
    let b = normalize_chord(b);
    let a_strokes: Vec<&str> = a.split_whitespace().collect();
    let b_strokes: Vec<&str> = b.split_whitespace().collect();
    if a_strokes.is_empty() || b_strokes.is_empty() {
        return None;
    }
    if a_strokes == b_strokes {
        return Some(Collision::Same);
    }
    if (a_strokes.len() == 1 && b_strokes.len() == 2 && a_strokes[0] == b_strokes[0])
        || (b_strokes.len() == 1 && a_strokes.len() == 2 && b_strokes[0] == a_strokes[0])
    {
        return Some(Collision::Prefix);
    }
    None
}

/// Mutually exclusive page scopes in Oxel.
///
/// Only one page tab is active at a time, so two bindings whose contexts belong
/// to different pages can never be active together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageScope {
    Inbox,
    Thread,
    Search,
    Discussion,
    Wiki,
    Code,
    Actions,
    Agents,
    Create,
    Milestones,
    Labels,
    Profile,
    Project,
    Home,
    Gists,
    GistForm,
    Drafts,
    History,
    RuleForm,
    ChangeFiles,
    RepoForm,
    IssueDocument,
    Topic,
    FindAll,
    Local,
    Settings,
    ThemeMenu,
    FontMenu,
}

fn page_scope_of(atom: &str) -> Option<PageScope> {
    Some(match atom {
        "Inbox" | "InboxList" => PageScope::Inbox,
        "Thread" => PageScope::Thread,
        "Search" | "Choosing" | "Confirming" => PageScope::Search,
        "Discussion" => PageScope::Discussion,
        "Wiki" => PageScope::Wiki,
        "Code" => PageScope::Code,
        "Actions" => PageScope::Actions,
        "Agents" => PageScope::Agents,
        "CreatePage" => PageScope::Create,
        "Milestones" => PageScope::Milestones,
        "Labels" => PageScope::Labels,
        "Profile" => PageScope::Profile,
        "Project" | "DraftPanel" | "CellInput" | "AddInput" | "ProjectFilter" => PageScope::Project,
        "Home" => PageScope::Home,
        "Gists" => PageScope::Gists,
        "GistForm" => PageScope::GistForm,
        "Drafts" => PageScope::Drafts,
        "History" => PageScope::History,
        "RuleForm" | "RuleField" => PageScope::RuleForm,
        "ChangeFiles" | "CommitBox" => PageScope::ChangeFiles,
        "RepoForm" => PageScope::RepoForm,
        "IssueDocument" => PageScope::IssueDocument,
        "Topic" => PageScope::Topic,
        "FindAll" => PageScope::FindAll,
        "Local" => PageScope::Local,
        "SettingsPage" | "SettingsSearch" => PageScope::Settings,
        "ThemeMenu" => PageScope::ThemeMenu,
        "FontMenu" => PageScope::FontMenu,
        // Window-wide or shared overlays (`Oxel`, `Input`, `Findable`, `FindBar`, `Picker`, `MarkdownEditor`, `SideMenu`).
        _ => return None,
    })
}

fn scopes_compatible(a: PageScope, b: PageScope) -> bool {
    a == b
        || matches!(
            (a, b),
            (PageScope::Search, PageScope::Discussion | PageScope::Wiki)
                | (PageScope::Discussion | PageScope::Wiki, PageScope::Search)
        )
}

#[derive(Default)]
struct ParsedContext<'a> {
    positives: HashSet<&'a str>,
    negatives: HashSet<&'a str>,
    requires_input: bool,
    forbids_input: bool,
    scope: Option<PageScope>,
}

fn parse_context(ctx: Option<&str>) -> ParsedContext<'_> {
    let mut parsed = ParsedContext::default();
    let Some(ctx) = ctx else { return parsed };
    for raw in ctx.split(|c: char| c.is_whitespace() || matches!(c, '&' | '>' | '|' | '(' | ')')) {
        if raw.is_empty() {
            continue;
        }
        if let Some(neg) = raw.strip_prefix('!') {
            if neg == "Input" {
                parsed.forbids_input = true;
            }
            parsed.negatives.insert(neg);
        } else {
            if raw == "Input" {
                parsed.requires_input = true;
            }
            if raw == "InboxList" {
                // `InboxList` only has focus when the list, not its search field, is focused.
                parsed.forbids_input = true;
            }
            parsed.positives.insert(raw);
            if let Some(scope) = page_scope_of(raw) {
                // Keep the most specific scope if both `Search` and `Discussion`/`Wiki` appear.
                parsed.scope = match parsed.scope {
                    Some(PageScope::Discussion | PageScope::Wiki) => parsed.scope,
                    _ => Some(scope),
                };
            }
        }
    }
    parsed
}

/// Decides whether two GPUI key contexts can be active at the same time:
/// 1. `Input` vs `!Input` (or `InboxList`) cannot both hold.
/// 2. Any positive atom `X` in one contradicted by `!X` in the other cannot both hold.
/// 3. Two mutually exclusive page scopes (e.g. `Inbox` vs `Thread`, `Code` vs `Project`)
///    are never open in the same active tab, so they do not overlap.
/// 4. Window-wide or shared contexts (`None`, `Oxel`, `Findable`, `Picker`, `MarkdownEditor`)
///    overlap any non-contradicting context.
pub fn contexts_overlap(a: Option<&str>, b: Option<&str>) -> bool {
    let a = parse_context(a);
    let b = parse_context(b);
    if (a.requires_input && b.forbids_input) || (b.requires_input && a.forbids_input) {
        return false;
    }
    if a.positives.iter().any(|p| b.negatives.contains(p)) || b.positives.iter().any(|p| a.negatives.contains(p)) {
        return false;
    }
    if let (Some(sa), Some(sb)) = (a.scope, b.scope)
        && !scopes_compatible(sa, sb)
    {
        return false;
    }
    true
}

/// Finds all active bindings that conflict with assigning `new_chord` to `target_action` in `target_contexts`.
pub fn find_conflicts<'a>(
    target_action: &str,
    target_contexts: &[Option<String>],
    new_chord: &str,
    active: &'a [ActiveBinding],
) -> Vec<Conflict<'a>> {
    let target_effs: Vec<Option<String>> = if target_contexts.is_empty() {
        vec![guard_plain_context(None, new_chord)]
    } else {
        target_contexts.iter().map(|c| guard_plain_context(c.as_deref(), new_chord)).collect()
    };
    let mut out = Vec::new();
    for existing in active {
        if existing.action == target_action {
            continue;
        }
        let Some(kind) = keys_collide(new_chord, &existing.keys) else { continue };
        let existing_effs: Vec<Option<String>> = if existing.contexts.is_empty() {
            vec![guard_plain_context(None, &existing.keys)]
        } else {
            existing.contexts.iter().map(|c| guard_plain_context(c.as_deref(), &existing.keys)).collect()
        };
        let overlaps =
            target_effs.iter().any(|tc| existing_effs.iter().any(|ec| contexts_overlap(tc.as_deref(), ec.as_deref())));
        if overlaps {
            out.push(Conflict { existing, kind });
        }
    }
    out
}

/// One directive parsed from a `[keys]` entry value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyWord<'a> {
    Add(&'a str),
    Remove(&'a str),
}

/// Splits a `[keys]` value into space-separated `Add(action)` and `Remove(action)` words.
/// An empty or whitespace-only value yields an empty vec (which means "unbind everywhere").
pub fn parse_key_words(value: &str) -> Vec<KeyWord<'_>> {
    value
        .split_whitespace()
        .map(|w| match w.strip_prefix('-') {
            Some(act) => KeyWord::Remove(act),
            None => KeyWord::Add(w),
        })
        .collect()
}

/// True if `user_keys` disables `action` on `default_key` (either via `""` or `-action`).
pub fn is_default_disabled(user_keys: &BTreeMap<String, String>, default_key: &str, action: &str) -> bool {
    let norm = normalize_chord(default_key);
    user_keys.iter().any(|(k, v)| {
        if normalize_chord(k) != norm {
            return false;
        }
        let words = parse_key_words(v);
        words.is_empty() || words.iter().any(|w| matches!(w, KeyWord::Remove(a) if *a == action))
    })
}

/// Planned edits to `[keys]`: keys to delete and `(key, value)` pairs to write.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeyEdits {
    pub remove: Vec<String>,
    pub set: Vec<(String, String)>,
}

fn find_entry_key(map: &BTreeMap<String, String>, chord: &str) -> Option<String> {
    let norm = normalize_chord(chord);
    map.keys().find(|k| normalize_chord(k) == norm).cloned()
}

/// Adds `word` to `chord`'s entry in `working`. Never creates an empty-string value.
fn add_word(working: &mut BTreeMap<String, String>, chord: &str, word: &str) {
    let key = find_entry_key(working, chord).unwrap_or_else(|| chord.to_string());
    let mut words: Vec<String> =
        working.get(&key).map(|v| v.split_whitespace().map(String::from).collect()).unwrap_or_default();
    if !words.iter().any(|w| w == word) {
        words.push(word.to_string());
    }
    working.insert(key, words.join(" "));
}

/// Removes `word` from `chord`'s entry in `working`. Deletes the entry if its word list becomes empty.
fn remove_word(working: &mut BTreeMap<String, String>, chord: &str, word: &str) {
    let Some(key) = find_entry_key(working, chord) else { return };
    let Some(val) = working.get(&key) else { return };
    if val.trim().is_empty() {
        return;
    }
    let words: Vec<&str> = val.split_whitespace().filter(|w| *w != word).collect();
    if words.is_empty() {
        working.remove(&key);
    } else {
        working.insert(key, words.join(" "));
    }
}

/// Takes `chord` away from `action` alone: adds `-action` if `chord` is one of `defaults`,
/// or removes `action` from the entry if it came from the file.
fn take_key_from(working: &mut BTreeMap<String, String>, chord: &str, action: &str, defaults: &[String]) {
    let norm = normalize_chord(chord);
    remove_word(working, chord, action);
    if defaults.iter().any(|d| normalize_chord(d) == norm) {
        let already_globally_unbound =
            find_entry_key(working, chord).and_then(|k| working.get(&k)).is_some_and(|v| v.trim().is_empty());
        if !already_globally_unbound {
            add_word(working, chord, &format!("-{action}"));
        }
    }
}

fn diff_maps(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> KeyEdits {
    let mut edits = KeyEdits::default();
    for k in before.keys() {
        if !after.contains_key(k) {
            edits.remove.push(k.clone());
        }
    }
    for (k, v) in after {
        if before.get(k) != Some(v) {
            edits.set.push((k.clone(), v.clone()));
        }
    }
    edits
}

/// Plans `[keys]` edits to assign `new_chord` to `action`, taking away its previous active keys
/// and taking away each displaced conflicting action's key (`(action, key, defaults)`).
pub fn plan_change(
    user_keys: &BTreeMap<String, String>,
    action: &str,
    defaults: &[String],
    active: &[String],
    new_chord: &str,
    displaced: &[(String, String, Vec<String>)],
) -> KeyEdits {
    let mut working = user_keys.clone();
    let new_norm = normalize_chord(new_chord);

    // Take away each displaced action's conflicting key.
    for (other_action, other_key, other_defaults) in displaced {
        take_key_from(&mut working, other_key, other_action, other_defaults);
    }

    // Take away the target action's previous keys (other than `new_chord`).
    for old in active {
        if normalize_chord(old) != new_norm {
            take_key_from(&mut working, old, action, defaults);
        }
    }

    // Give `new_chord` to `action`.
    let minus = format!("-{action}");
    remove_word(&mut working, new_chord, &minus);
    if let Some(k) = find_entry_key(&working, new_chord)
        && working.get(&k).is_some_and(|v| v.trim().is_empty())
    {
        working.remove(&k);
    }
    let is_default = defaults.iter().any(|d| normalize_chord(d) == new_norm);
    if !is_default {
        add_word(&mut working, new_chord, action);
    }

    diff_maps(user_keys, &working)
}

/// Plans `[keys]` edits to remove all active keys from `action` without touching other actions.
pub fn plan_remove(
    user_keys: &BTreeMap<String, String>,
    action: &str,
    defaults: &[String],
    active: &[String],
) -> KeyEdits {
    let mut working = user_keys.clone();
    for key in active {
        take_key_from(&mut working, key, action, defaults);
    }
    diff_maps(user_keys, &working)
}

/// Plans `[keys]` edits to reset `action`: removes only words about `action`, leaving other words
/// in the same entry intact, and deletes entries that become empty.
pub fn plan_reset_row(user_keys: &BTreeMap<String, String>, action: &str, defaults: &[String]) -> KeyEdits {
    let mut working = user_keys.clone();
    let minus = format!("-{action}");
    let keys: Vec<String> = working.keys().cloned().collect();
    for k in keys {
        let Some(val) = working.get(&k).cloned() else { continue };
        if val.trim().is_empty() {
            if defaults.iter().any(|d| normalize_chord(d) == normalize_chord(&k)) {
                working.remove(&k);
            }
            continue;
        }
        let kept: Vec<&str> = val.split_whitespace().filter(|w| *w != action && *w != minus.as_str()).collect();
        if kept.is_empty() {
            working.remove(&k);
        } else {
            working.insert(k, kept.join(" "));
        }
    }
    diff_maps(user_keys, &working)
}

/// Plans `[keys]` edits for "Reset all": removes all valid words and `""` entries,
/// leaving unknown/invalid words and entries untouched.
pub fn plan_reset_all(
    user_keys: &BTreeMap<String, String>,
    is_valid_key: impl Fn(&str) -> bool,
    is_valid_action: impl Fn(&str) -> bool,
) -> KeyEdits {
    let mut working = user_keys.clone();
    let keys: Vec<String> = working.keys().cloned().collect();
    for k in keys {
        if !is_valid_key(&k) {
            continue;
        }
        let Some(val) = working.get(&k).cloned() else { continue };
        if val.trim().is_empty() {
            working.remove(&k);
            continue;
        }
        let kept: Vec<&str> = val
            .split_whitespace()
            .filter(|w| {
                let name = w.strip_prefix('-').unwrap_or(w);
                name.is_empty() || !is_valid_action(name)
            })
            .collect();
        if kept.is_empty() {
            working.remove(&k);
        } else {
            working.insert(k, kept.join(" "));
        }
    }
    diff_maps(user_keys, &working)
}

/// Matches a shortcut row against a search query by words of its action/section or by its keys (`"cmd-k"`, `"⌘K"`).
pub fn matches_search(query: &str, name: &str, section: &str, keys: &[String]) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let q_lower = q.to_lowercase();
    let haystack = format!("{name} {section}").to_lowercase();
    if q_lower.split_whitespace().all(|word| haystack.contains(word)) {
        return true;
    }
    let q_norm = parse_chord(q).ok();
    let q_compact = q_lower.replace([' ', '-', '+'], "");
    for k in keys {
        let k_lower = k.to_lowercase();
        let display = format_chord(k).to_lowercase();
        if k_lower.contains(&q_lower)
            || display.contains(&q_lower)
            || k_lower.replace([' ', '-'], "").contains(&q_compact)
            || display.replace(' ', "").contains(&q_compact)
        {
            return true;
        }
        if let Some(ref norm) = q_norm
            && normalize_chord(k).contains(norm)
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
#[path = "shortcut_rules_checks.rs"]
mod tests;
