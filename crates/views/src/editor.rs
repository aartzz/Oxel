//! Markdown text editor with formatting toolbar, shortcuts, suggestions, and @/#/emoji completions.

mod files;

use std::ops::Range;

use github::models::User;
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, InputEvent, Octicon, Textarea, TextareaState, color, octicon};

use crate::{
    avatar,
    bits::{hstack, vstack},
    hub,
};

gpui_kit::actions!(editor, [Bold, Italic, Code, Link, Quote]);

pub fn bind_keys(cx: &mut App) {
    let ctx = Some("MarkdownEditor && Input");
    cx.bind_keys([
        KeyBinding::new("cmd-b", Bold, ctx),
        KeyBinding::new("cmd-i", Italic, ctx),
        KeyBinding::new("cmd-e", Code, ctx),
        KeyBinding::new("cmd-k", Link, ctx),
        KeyBinding::new("cmd-shift-.", Quote, ctx),
    ]);
}

/// Result of a pure text transformation: new full text and resulting UTF-8 selection range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditResult {
    pub text: String,
    pub selection: Range<usize>,
}

/// Formatting actions exposed by the toolbar and keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Heading,
    Bold,
    Italic,
    Quote,
    Code,
    Link,
    BulletList,
    NumberedList,
    TaskList,
}

/// What kind of completion popup is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    Mention,
    Issue,
    Emoji,
}

/// An active completion trigger at the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    /// Byte range including the leading `@`, `#`, or `:`.
    pub range: Range<usize>,
    /// Text typed after the trigger character.
    pub query: String,
}

fn clamp_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(range.start.min(text.len()));
    let end = text.floor_char_boundary(range.end.min(text.len()));
    if start <= end { start..end } else { end..start }
}

/// Wraps or unwraps `range` with symmetric `marker` (e.g. `**`, `_`, `` ` ``).
fn toggle_wrap(text: &str, range: Range<usize>, marker: &str) -> EditResult {
    let range = clamp_range(text, range);
    let m = marker.len();
    let before = &text[..range.start];
    let selected = &text[range.clone()];
    let after = &text[range.end..];

    // Case 1: markers sit immediately outside the selection.
    if before.ends_with(marker) && after.starts_with(marker) {
        let mut out = String::with_capacity(text.len() - 2 * m);
        out.push_str(&before[..before.len() - m]);
        out.push_str(selected);
        out.push_str(&after[m..]);
        let start = range.start - m;
        return EditResult { text: out, selection: start..start + selected.len() };
    }

    // Case 2: markers are included inside the selection.
    if selected.len() >= 2 * m && selected.starts_with(marker) && selected.ends_with(marker) {
        let inner = &selected[m..selected.len() - m];
        let mut out = String::with_capacity(text.len() - 2 * m);
        out.push_str(before);
        out.push_str(inner);
        out.push_str(after);
        return EditResult { text: out, selection: range.start..range.start + inner.len() };
    }

    // Otherwise wrap.
    let mut out = String::with_capacity(text.len() + 2 * m);
    out.push_str(before);
    out.push_str(marker);
    out.push_str(selected);
    out.push_str(marker);
    out.push_str(after);
    let start = range.start + m;
    EditResult { text: out, selection: start..start + selected.len() }
}

/// Wraps or unwraps a multi-line selection in fenced code blocks.
fn toggle_fence(text: &str, range: Range<usize>) -> EditResult {
    let range = clamp_range(text, range);
    let before = &text[..range.start];
    let selected = &text[range.clone()];
    let after = &text[range.end..];

    if selected.starts_with("```\n") && selected.ends_with("\n```") && selected.len() >= 8 {
        let inner = &selected[4..selected.len() - 4];
        let mut out = String::with_capacity(text.len() - 8);
        out.push_str(before);
        out.push_str(inner);
        out.push_str(after);
        return EditResult { text: out, selection: range.start..range.start + inner.len() };
    }

    let open = if before.is_empty() || before.ends_with('\n') { "```\n" } else { "\n```\n" };
    let close = if after.is_empty() || after.starts_with('\n') { "\n```" } else { "\n```\n" };
    let mut out = String::with_capacity(text.len() + open.len() + close.len());
    out.push_str(before);
    out.push_str(open);
    out.push_str(selected);
    out.push_str(close);
    out.push_str(after);
    let start = range.start + open.len();
    EditResult { text: out, selection: start..start + selected.len() }
}

/// Wraps or unwraps a Markdown link `[text](url)`.
fn toggle_link(text: &str, range: Range<usize>) -> EditResult {
    let range = clamp_range(text, range);
    let before = &text[..range.start];
    let selected = &text[range.clone()];
    let after = &text[range.end..];

    // Unwrap `[label](url)` if the whole link is selected.
    if let Some(rest) = selected.strip_prefix('[')
        && let Some((label, tail)) = rest.split_once("](")
        && tail.ends_with(')')
    {
        let mut out = String::with_capacity(text.len());
        out.push_str(before);
        out.push_str(label);
        out.push_str(after);
        return EditResult { text: out, selection: range.start..range.start + label.len() };
    }

    let is_url = selected.starts_with("https://") || selected.starts_with("http://");
    let mut out = String::with_capacity(text.len() + 10);
    out.push_str(before);
    if is_url {
        out.push_str("[text](");
        out.push_str(selected);
        out.push(')');
        out.push_str(after);
        let start = range.start + 1;
        EditResult { text: out, selection: start..start + 4 }
    } else {
        out.push('[');
        out.push_str(selected);
        out.push_str("](url)");
        out.push_str(after);
        let url_start = range.start + 1 + selected.len() + 2;
        EditResult { text: out, selection: url_start..url_start + 3 }
    }
}

/// Expands `range` to the full lines it touches and toggles a per-line prefix.
fn toggle_line_prefix(text: &str, range: Range<usize>, format: Format) -> EditResult {
    let range = clamp_range(text, range);
    let block_start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let block_end = if range.end > range.start && text[..range.end].ends_with('\n') {
        range.end - 1
    } else {
        text[range.end..].find('\n').map_or(text.len(), |i| range.end + i)
    };
    let block_end = block_end.max(block_start);
    let block = &text[block_start..block_end];
    let lines: Vec<&str> = block.split('\n').collect();

    fn strip_numbered(line: &str) -> Option<&str> {
        let digits = line.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && line[digits..].starts_with(". ") { Some(&line[digits + 2..]) } else { None }
    }

    let all_have = match format {
        Format::Heading => lines.iter().all(|l| l.starts_with("### ")),
        Format::Quote => lines.iter().all(|l| l.starts_with("> ")),
        Format::BulletList => lines.iter().all(|l| l.starts_with("- ")),
        Format::NumberedList => lines.iter().all(|l| strip_numbered(l).is_some()),
        Format::TaskList => lines.iter().all(|l| l.starts_with("- [ ] ") || l.starts_with("- [x] ")),
        _ => false,
    };

    let mut replaced = String::with_capacity(block.len() + lines.len() * 6);
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            replaced.push('\n');
        }
        if all_have {
            let stripped = match format {
                Format::Heading => line.strip_prefix("### ").unwrap_or(line),
                Format::Quote => line.strip_prefix("> ").unwrap_or(line),
                Format::BulletList => line.strip_prefix("- ").unwrap_or(line),
                Format::NumberedList => strip_numbered(line).unwrap_or(line),
                Format::TaskList => line.strip_prefix("- [ ] ").or_else(|| line.strip_prefix("- [x] ")).unwrap_or(line),
                _ => line,
            };
            replaced.push_str(stripped);
        } else {
            match format {
                Format::Heading => {
                    replaced.push_str("### ");
                    replaced.push_str(line);
                }
                Format::Quote => {
                    replaced.push_str("> ");
                    replaced.push_str(line);
                }
                Format::BulletList => {
                    replaced.push_str("- ");
                    replaced.push_str(line);
                }
                Format::NumberedList => {
                    replaced.push_str(&format!("{}. ", i + 1));
                    replaced.push_str(line);
                }
                Format::TaskList => {
                    replaced.push_str("- [ ] ");
                    replaced.push_str(line);
                }
                _ => replaced.push_str(line),
            }
        }
    }

    let mut out = String::with_capacity(text.len() + replaced.len());
    out.push_str(&text[..block_start]);
    out.push_str(&replaced);
    out.push_str(&text[block_end..]);
    let new_sel = if range.is_empty() {
        let pos = block_start + replaced.len();
        pos..pos
    } else {
        block_start..block_start + replaced.len()
    };
    EditResult { text: out, selection: new_sel }
}

/// Applies a Markdown formatting action to `text` at `range`, returning the new text and selection.
pub fn apply_format(text: &str, range: Range<usize>, format: Format) -> EditResult {
    let range = clamp_range(text, range);
    match format {
        Format::Bold => toggle_wrap(text, range, "**"),
        Format::Italic => toggle_wrap(text, range, "_"),
        Format::Code => {
            if text[range.clone()].contains('\n') {
                toggle_fence(text, range)
            } else {
                toggle_wrap(text, range, "`")
            }
        }
        Format::Link => toggle_link(text, range),
        Format::Heading | Format::Quote | Format::BulletList | Format::NumberedList | Format::TaskList => {
            toggle_line_prefix(text, range, format)
        }
    }
}

/// Inserts a GitHub ```suggestion block containing `code`, leaving `code` selected for editing.
pub fn insert_suggestion(text: &str, range: Range<usize>, code: &str) -> EditResult {
    let range = clamp_range(text, range);
    let before = &text[..range.start];
    let after = &text[range.end..];
    let lead = if before.is_empty() || before.ends_with('\n') { "" } else { "\n" };
    let header = "```suggestion\n";
    let footer = if after.is_empty() || after.starts_with('\n') { "\n```" } else { "\n```\n" };
    let mut out = String::with_capacity(text.len() + lead.len() + header.len() + code.len() + footer.len());
    out.push_str(before);
    out.push_str(lead);
    out.push_str(header);
    let sel_start = out.len();
    out.push_str(code);
    let sel_end = out.len();
    out.push_str(footer);
    out.push_str(after);
    EditResult { text: out, selection: sel_start..sel_end }
}

/// Detects an active `@mention`, `#issue`, or `:emoji` trigger immediately before `cursor`.
pub fn detect_trigger(text: &str, cursor: usize) -> Option<Trigger> {
    let cursor = text.floor_char_boundary(cursor.min(text.len()));
    let before = &text[..cursor];
    let mut start = cursor;
    for (idx, ch) in before.char_indices().rev() {
        if ch.is_whitespace() {
            return None;
        }
        if matches!(ch, '@' | '#' | ':') {
            let preceded_ok = idx == 0
                || before[..idx]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '>' | '/'));
            if !preceded_ok {
                return None;
            }
            let query = &before[idx + ch.len_utf8()..];
            let kind = match ch {
                '@' => TriggerKind::Mention,
                '#' => TriggerKind::Issue,
                ':' => {
                    if query.is_empty() || query.contains(':') {
                        return None;
                    }
                    TriggerKind::Emoji
                }
                _ => return None,
            };
            start = idx;
            return Some(Trigger { kind, range: start..cursor, query: query.to_string() });
        }
    }
    let _ = start;
    None
}

/// Replaces `range` with `replacement` and places the cursor after it.
pub fn apply_completion(text: &str, range: Range<usize>, replacement: &str) -> EditResult {
    let range = clamp_range(text, range);
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..range.start]);
    out.push_str(replacement);
    let cursor = out.len();
    out.push_str(&text[range.end..]);
    EditResult { text: out, selection: cursor..cursor }
}

fn utf16_to_utf8(text: &str, utf16_offset: usize) -> usize {
    let mut u16_pos = 0;
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos >= utf16_offset {
            return byte_idx;
        }
        u16_pos += ch.len_utf16();
    }
    text.len()
}

fn utf8_to_utf16(text: &str, byte_offset: usize) -> usize {
    let clamped = text.floor_char_boundary(byte_offset.min(text.len()));
    text[..clamped].encode_utf16().count()
}

/// Most commonly used GitHub emoji shortcodes.
pub const EMOJIS: &[(&str, &str)] = &[
    ("+1", "👍"),
    ("-1", "👎"),
    ("100", "💯"),
    ("1234", "🔢"),
    ("airplane", "✈️"),
    ("alarm_clock", "⏰"),
    ("alien", "👽"),
    ("ambulance", "🚑"),
    ("anchor", "⚓"),
    ("angel", "😇"),
    ("angry", "😠"),
    ("art", "🎨"),
    ("astonished", "😲"),
    ("balloon", "🎈"),
    ("banana", "🍌"),
    ("beer", "🍺"),
    ("bell", "🔔"),
    ("blush", "😊"),
    ("book", "📖"),
    ("bookmark", "🔖"),
    ("boom", "💥"),
    ("brain", "🧠"),
    ("broken_heart", "💔"),
    ("bug", "🐛"),
    ("bulb", "💡"),
    ("cake", "🍰"),
    ("calendar", "📆"),
    ("camera", "📷"),
    ("check", "✅"),
    ("clap", "👏"),
    ("clipboard", "📋"),
    ("clock1", "🕐"),
    ("cloud", "☁️"),
    ("coffee", "☕"),
    ("cold_sweat", "😰"),
    ("computer", "💻"),
    ("confetti_ball", "🎊"),
    ("confused", "😕"),
    ("construction", "🚧"),
    ("cool", "😎"),
    ("cry", "😢"),
    ("dart", "🎯"),
    ("dizzy", "💫"),
    ("dog", "🐶"),
    ("earth_americas", "🌎"),
    ("exclamation", "❗"),
    ("exploding_head", "🤯"),
    ("expressionless", "😑"),
    ("eyes", "👀"),
    ("facepalm", "🤦"),
    ("fast_forward", "⏩"),
    ("fire", "🔥"),
    ("fist", "✊"),
    ("flushed", "😳"),
    ("frowning", "😦"),
    ("gear", "⚙️"),
    ("gem", "💎"),
    ("ghost", "👻"),
    ("gift", "🎁"),
    ("globe_with_meridians", "🌐"),
    ("green_heart", "💚"),
    ("grimacing", "😬"),
    ("grin", "😁"),
    ("grinning", "😀"),
    ("hammer", "🔨"),
    ("hand", "✋"),
    ("handshake", "🤝"),
    ("heart", "❤️"),
    ("heart_eyes", "😍"),
    ("heavy_check_mark", "✔️"),
    ("heavy_plus_sign", "➕"),
    ("hooray", "🎉"),
    ("hourglass", "⌛"),
    ("house", "🏠"),
    ("hugging_face", "🤗"),
    ("innocent", "😇"),
    ("joy", "😂"),
    ("key", "🔑"),
    ("kissing_heart", "😘"),
    ("laughing", "😆"),
    ("link", "🔗"),
    ("lock", "🔒"),
    ("mag", "🔍"),
    ("memo", "📝"),
    ("metal", "🤘"),
    ("mind_blown", "🤯"),
    ("moneybag", "💰"),
    ("muscle", "💪"),
    ("nerd_face", "🤓"),
    ("neutral_face", "😐"),
    ("no_entry", "⛔"),
    ("ok_hand", "👌"),
    ("open_mouth", "😮"),
    ("package", "📦"),
    ("partying_face", "🥳"),
    ("pencil", "✏️"),
    ("pencil2", "✏️"),
    ("pensive", "😔"),
    ("persevere", "😣"),
    ("pin", "📌"),
    ("point_right", "👉"),
    ("point_up", "☝️"),
    ("poop", "💩"),
    ("pray", "🙏"),
    ("purple_heart", "💜"),
    ("pushpin", "📌"),
    ("question", "❓"),
    ("rage", "😡"),
    ("raised_hands", "🙌"),
    ("recycle", "♻️"),
    ("red_circle", "🔴"),
    ("relaxed", "☺️"),
    ("relieved", "😌"),
    ("rocket", "🚀"),
    ("rofl", "🤣"),
    ("roll_eyes", "🙄"),
    ("rotating_light", "🚨"),
    ("saluting_face", "🫡"),
    ("scream", "😱"),
    ("see_no_evil", "🙈"),
    ("shield", "🛡️"),
    ("ship", "🚢"),
    ("shipit", "🚢"),
    ("shrug", "🤷"),
    ("skull", "💀"),
    ("sleeping", "😴"),
    ("slightly_smiling_face", "🙂"),
    ("smile", "😄"),
    ("smiley", "😃"),
    ("smirk", "😏"),
    ("sob", "😭"),
    ("sparkles", "✨"),
    ("speech_balloon", "💬"),
    ("star", "⭐"),
    ("star2", "🌟"),
    ("stuck_out_tongue", "😛"),
    ("sunglasses", "😎"),
    ("sweat", "😓"),
    ("sweat_smile", "😅"),
    ("tada", "🎉"),
    ("thinking", "🤔"),
    ("thumbsdown", "👎"),
    ("thumbsup", "👍"),
    ("tired_face", "😫"),
    ("trophy", "🏆"),
    ("unamused", "😒"),
    ("unlock", "🔓"),
    ("upside_down_face", "🙃"),
    ("v", "✌️"),
    ("warning", "⚠️"),
    ("wave", "👋"),
    ("weary", "😩"),
    ("white_check_mark", "✅"),
    ("wink", "😉"),
    ("wrench", "🔧"),
    ("x", "❌"),
    ("yum", "😋"),
    ("zap", "⚡"),
    ("zzz", "💤"),
];

#[derive(Debug, Clone)]
struct Candidate {
    label: String,
    detail: Option<String>,
    insert: String,
    avatar_url: Option<String>,
    prefix: Option<String>,
}

struct Completion {
    trigger: Trigger,
    items: Vec<Candidate>,
    cursor: usize,
}

/// Emitted when the editor's text changes.
pub enum EditorEvent {
    Change,
}

impl EventEmitter<EditorEvent> for MarkdownEditor {}

pub struct MarkdownEditor {
    textarea: Entity<TextareaState>,
    account: u64,
    repo: String,
    people: Vec<User>,
    suggestion: Option<String>,
    completion: Option<Completion>,
    files: files::Files,
}

impl MarkdownEditor {
    pub fn new(
        account: u64,
        repo: String,
        placeholder: impl Into<SharedString>,
        default_value: impl Into<SharedString>,
        rows: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder: SharedString = placeholder.into();
        let default_value: SharedString = default_value.into();
        let textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(rows.0, rows.1)
                .placeholder(placeholder)
                .default_value(default_value)
        });
        cx.subscribe_in(&textarea, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.update_completion(window, cx);
                this.show_files(window, cx);
                cx.emit(EditorEvent::Change);
                cx.notify();
            }
            InputEvent::Blur if this.completion.take().is_some() => cx.notify(),
            _ => {}
        })
        .detach();
        Self { textarea, account, repo, people: vec![], suggestion: None, completion: None, files: Default::default() }
    }

    pub fn set_people(&mut self, people: Vec<User>) {
        self.people = people;
    }

    pub fn set_suggestion(&mut self, suggestion: Option<String>) {
        self.suggestion = suggestion;
    }

    pub fn value(&self, cx: &App) -> SharedString {
        self.textarea.read(cx).value()
    }

    pub fn set_value(&mut self, value: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text: SharedString = value.into();
        self.files_left(&text);
        self.textarea.update(cx, |t, cx| t.set_value(text, window, cx));
        self.completion = None;
        self.show_files(window, cx);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.textarea.update(cx, |t, cx| t.focus(window, cx));
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.textarea.focus_handle(cx).is_focused(window)
    }

    fn current_selection(&self, window: &mut Window, cx: &mut Context<Self>) -> (String, Range<usize>) {
        self.textarea.update(cx, |t, cx| {
            let text = t.value().to_string();
            let u16_range = t.selected_text_range(true, window, cx).map(|s| s.range).unwrap_or(0..0);
            let range = utf16_to_utf8(&text, u16_range.start)..utf16_to_utf8(&text, u16_range.end);
            (text, range)
        })
    }

    fn apply_result(&mut self, res: EditResult, window: &mut Window, cx: &mut Context<Self>) {
        let u16_start = utf8_to_utf16(&res.text, res.selection.start);
        let u16_end = utf8_to_utf16(&res.text, res.selection.end);
        self.textarea.update(cx, |t, cx| {
            t.replace_all(res.text, window, cx);
            t.set_selected_text_range(u16_start..u16_end, window, cx);
            t.focus(window, cx);
        });
        self.completion = None;
        cx.emit(EditorEvent::Change);
        cx.notify();
    }

    /// Changes the text while the user is somewhere else, such as in the description of a picture.
    fn change_quietly(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let (_, range) = self.current_selection(window, cx);
        let end = utf8_to_utf16(&text, range.end);
        self.textarea.update(cx, |t, cx| {
            t.replace_all(text, window, cx);
            t.set_selected_text_range(end..end, window, cx);
        });
        self.completion = None;
        self.show_files(window, cx);
        cx.emit(EditorEvent::Change);
        cx.notify();
    }

    fn format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let (text, range) = self.current_selection(window, cx);
        let res = apply_format(&text, range, format);
        self.apply_result(res, window, cx);
    }

    fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.suggestion.clone() else { return };
        let (text, range) = self.current_selection(window, cx);
        let res = insert_suggestion(&text, range, &code);
        self.apply_result(res, window, cx);
    }

    fn update_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, range) = self.current_selection(window, cx);
        if !range.is_empty() {
            self.completion = None;
            return;
        }
        let Some(trigger) = detect_trigger(&text, range.end) else {
            self.completion = None;
            return;
        };
        let q = trigger.query.to_lowercase();
        let items: Vec<Candidate> = match trigger.kind {
            TriggerKind::Mention => self
                .people
                .iter()
                .filter(|u| {
                    q.is_empty()
                        || u.login.to_lowercase().contains(&q)
                        || u.name.as_deref().is_some_and(|n| n.to_lowercase().contains(&q))
                })
                .take(8)
                .map(|u| Candidate {
                    label: u.login.clone(),
                    detail: u.name.clone(),
                    insert: format!("@{} ", u.login),
                    avatar_url: Some(u.avatar_url.clone()),
                    prefix: None,
                })
                .collect(),
            TriggerKind::Issue => {
                let store = hub(cx).read(cx).store.clone();
                let found = store.find_items(self.account, &trigger.query, 12).unwrap_or_default();
                let mut same_repo: Vec<_> = found.iter().filter(|i| i.repo == self.repo).collect();
                let other: Vec<_> = found.iter().filter(|i| i.repo != self.repo).collect();
                same_repo.extend(other);
                same_repo
                    .into_iter()
                    .take(8)
                    .map(|i| {
                        let insert = if i.repo == self.repo {
                            format!("#{} ", i.number)
                        } else {
                            format!("{}#{} ", i.repo, i.number)
                        };
                        Candidate {
                            label: format!("#{} {}", i.number, i.title),
                            detail: (i.repo != self.repo).then(|| i.repo.clone()),
                            insert,
                            avatar_url: None,
                            prefix: None,
                        }
                    })
                    .collect()
            }
            TriggerKind::Emoji => EMOJIS
                .iter()
                .filter(|(name, _)| name.contains(q.as_str()))
                .take(8)
                .map(|(name, glyph)| Candidate {
                    label: format!(":{name}:"),
                    detail: None,
                    insert: format!(":{name}: "),
                    avatar_url: None,
                    prefix: Some((*glyph).into()),
                })
                .collect(),
        };
        if items.is_empty() {
            self.completion = None;
        } else {
            self.completion = Some(Completion { trigger, items, cursor: 0 });
        }
    }

    fn accept_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(comp) = self.completion.take() else { return };
        let Some(item) = comp.items.get(index) else { return };
        let (text, _) = self.current_selection(window, cx);
        let res = apply_completion(&text, comp.trigger.range, &item.insert);
        self.apply_result(res, window, cx);
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let files = self.file_button(cx);
        let btn = |id: &'static str, icon: Octicon, tip: &'static str, format: Format| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tip)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .tooltip(move |window, cx| ui::Tooltip::new(tip).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| this.format(format, window, cx)))
                .child(octicon(icon, p.fg_muted).size(px(14.)))
        };
        let sep = || div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(color(p.border_muted));
        let suggest = self.suggestion.is_some().then(|| {
            hstack(4.)
                .id("editor-suggest")
                .role(Role::Button)
                .aria_label("Suggest a change")
                .h(px(26.))
                .px(px(6.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)).text_color(color(p.fg_default)))
                .tooltip(|window, cx| ui::Tooltip::new("Insert a suggestion").build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.suggest(window, cx)))
                .child(octicon(Octicon::FileDiff, p.fg_muted).size(px(14.)))
                .child("Suggest")
        });

        hstack(2.)
            .w_full()
            .px(px(6.))
            .py(px(4.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(btn("fmt-heading", Octicon::Heading, "Add heading text", Format::Heading))
            .child(btn("fmt-bold", Octicon::Bold, "Add bold text (⌘B)", Format::Bold))
            .child(btn("fmt-italic", Octicon::Italic, "Add italic text (⌘I)", Format::Italic))
            .child(sep())
            .child(btn("fmt-quote", Octicon::Quote, "Insert a quote (⌘⇧.)", Format::Quote))
            .child(btn("fmt-code", Octicon::Code, "Insert code (⌘E)", Format::Code))
            .child(btn("fmt-link", Octicon::Link, "Add a link (⌘K)", Format::Link))
            .child(files)
            .child(sep())
            .child(btn("fmt-bullet", Octicon::ListUnordered, "Add a bulleted list", Format::BulletList))
            .child(btn("fmt-numbered", Octicon::ListOrdered, "Add a numbered list", Format::NumberedList))
            .child(btn("fmt-task", Octicon::Tasklist, "Add a task list", Format::TaskList))
            .when_some(suggest, |d, s| d.child(sep()).child(s))
    }

    fn completion_popup(&self, comp: &Completion, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let account = self.account;
        let rows: Vec<AnyElement> = comp
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let active = i == comp.cursor;
                hstack(8.)
                    .id(("comp-item", i))
                    .role(Role::ListItem)
                    .aria_label(item.label.clone())
                    .aria_selected(active)
                    .w_full()
                    .px(px(10.))
                    .py(px(6.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.accept_completion(i, window, cx);
                        }),
                    )
                    .children(item.avatar_url.as_deref().map(|u| avatar(account, u, 18., cx)))
                    .children(item.prefix.as_ref().map(|g| div().w(px(20.)).text_center().child(g.clone())))
                    .child(div().flex_1().min_w_0().truncate().child(item.label.clone()))
                    .children(
                        item.detail
                            .as_ref()
                            .map(|d| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(d.clone())),
                    )
                    .into_any_element()
            })
            .collect();

        deferred(
            vstack(0.)
                .id("editor-completion")
                .occlude()
                .absolute()
                .left_0()
                .bottom(px(-4.))
                .w(px(320.))
                .max_h(px(240.))
                .rounded(px(8.))
                .border_1()
                .border_color(color(p.overlay_border))
                .bg(color(p.overlay_bg))
                .shadow_lg()
                .overflow_hidden()
                .children(rows),
        )
        .with_priority(2)
        .into_any_element()
    }
}

impl Focusable for MarkdownEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.textarea.focus_handle(cx)
    }
}

impl Render for MarkdownEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let popup = self.completion.as_ref().map(|c| self.completion_popup(c, cx));
        let files = self.file_rows(cx);
        let this = cx.weak_entity();
        vstack(0.)
            .id("markdown-editor")
            .key_context("MarkdownEditor")
            .relative()
            .w_full()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Bold, window, cx| this.format(Format::Bold, window, cx)))
            .on_action(cx.listener(|this, _: &Italic, window, cx| this.format(Format::Italic, window, cx)))
            .on_action(cx.listener(|this, _: &Code, window, cx| this.format(Format::Code, window, cx)))
            .on_action(cx.listener(|this, _: &Link, window, cx| this.format(Format::Link, window, cx)))
            .on_action(cx.listener(|this, _: &Quote, window, cx| this.format(Format::Quote, window, cx)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(color(p.border_accent_emphasis)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.drop_files(paths, window, cx)))
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let Some(comp) = &mut this.completion else { return };
                match e.keystroke.key.as_str() {
                    "up" => {
                        cx.stop_propagation();
                        comp.cursor = comp.cursor.saturating_sub(1);
                        cx.notify();
                    }
                    "down" => {
                        cx.stop_propagation();
                        comp.cursor = (comp.cursor + 1).min(comp.items.len().saturating_sub(1));
                        cx.notify();
                    }
                    "enter" | "tab" if !e.keystroke.modifiers.platform => {
                        cx.stop_propagation();
                        let idx = comp.cursor;
                        this.accept_completion(idx, window, cx);
                    }
                    "escape" => {
                        cx.stop_propagation();
                        this.completion = None;
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(self.toolbar(cx))
            .child(Textarea::new(&self.textarea).bordered(false).on_paste(move |item, window, cx| {
                this.update(cx, |this, cx| this.paste_files(item, window, cx)).unwrap_or(false)
            }))
            .children(files)
            .children(popup)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn bold_and_italic_wrap_and_unwrap() {
        let r = apply_format("hello world", 6..11, Format::Bold);
        assert_eq!(r.text, "hello **world**");
        assert_eq!(r.selection, 8..13);

        // Unwrap when markers are outside selection.
        let r2 = apply_format(&r.text, r.selection, Format::Bold);
        assert_eq!(r2.text, "hello world");
        assert_eq!(r2.selection, 6..11);

        // Unwrap when markers are inside selection.
        let r3 = apply_format("hello **world**", 6..15, Format::Bold);
        assert_eq!(r3.text, "hello world");
        assert_eq!(r3.selection, 6..11);

        // Empty selection inserts markers with cursor between.
        let r4 = apply_format("hi ", 3..3, Format::Italic);
        assert_eq!(r4.text, "hi __");
        assert_eq!(r4.selection, 4..4);
    }

    #[test]
    fn unicode_selections_stay_on_char_boundaries() {
        let text = "héllo 🌍世界!";
        let start = "héllo ".len();
        let end = start + "🌍世界".len();
        let r = apply_format(text, start..end, Format::Bold);
        assert_eq!(r.text, "héllo **🌍世界**!");
        assert_eq!(&r.text[r.selection.clone()], "🌍世界");

        let r2 = apply_format(&r.text, r.selection, Format::Bold);
        assert_eq!(r2.text, text);
        assert_eq!(&r2.text[r2.selection], "🌍世界");
    }

    #[test]
    fn code_inline_and_multiline_fence() {
        let r = apply_format("use foo here", 4..7, Format::Code);
        assert_eq!(r.text, "use `foo` here");
        assert_eq!(r.selection, 5..8);

        let multi = "a\nlet x = 1;\nlet y = 2;\nb";
        let r = apply_format(multi, 2..23, Format::Code);
        assert_eq!(r.text, "a\n```\nlet x = 1;\nlet y = 2;\n```\nb");
        assert_eq!(&r.text[r.selection], "let x = 1;\nlet y = 2;");
    }

    #[test]
    fn link_wraps_text_or_url_and_unwraps() {
        let r = apply_format("click here please", 6..10, Format::Link);
        assert_eq!(r.text, "click [here](url) please");
        assert_eq!(&r.text[r.selection], "url");

        let r = apply_format("see https://example.com", 4..23, Format::Link);
        assert_eq!(r.text, "see [text](https://example.com)");
        assert_eq!(&r.text[r.selection], "text");

        let r = apply_format("a [b](c) d", 2..8, Format::Link);
        assert_eq!(r.text, "a b d");
        assert_eq!(r.selection, 2..3);
    }

    #[test]
    fn multiline_prefixes_toggle() {
        let text = "one\ntwo\nthree";
        let r = apply_format(text, 0..text.len(), Format::Quote);
        assert_eq!(r.text, "> one\n> two\n> three");
        let r2 = apply_format(&r.text, r.selection, Format::Quote);
        assert_eq!(r2.text, text);

        let r = apply_format(text, 0..text.len(), Format::NumberedList);
        assert_eq!(r.text, "1. one\n2. two\n3. three");
        let r2 = apply_format(&r.text, r.selection, Format::NumberedList);
        assert_eq!(r2.text, text);

        let r = apply_format("alpha\nbeta", 0..10, Format::TaskList);
        assert_eq!(r.text, "- [ ] alpha\n- [ ] beta");
        let r2 = apply_format(&r.text, r.selection, Format::TaskList);
        assert_eq!(r2.text, "alpha\nbeta");

        let r = apply_format("title", 2..2, Format::Heading);
        assert_eq!(r.text, "### title");
    }

    #[test]
    fn suggestion_block_selects_code() {
        let r = insert_suggestion("Please change:", 14..14, "let a = 2;");
        assert_eq!(r.text, "Please change:\n```suggestion\nlet a = 2;\n```");
        assert_eq!(&r.text[r.selection], "let a = 2;");
    }

    #[test]
    fn completion_triggers_and_application() {
        let t = detect_trigger("hi @ali", 7).unwrap();
        assert_eq!(t.kind, TriggerKind::Mention);
        assert_eq!(t.range, 3..7);
        assert_eq!(t.query, "ali");

        assert!(detect_trigger("foo@bar", 7).is_none());

        let t = detect_trigger("fixes #42", 9).unwrap();
        assert_eq!(t.kind, TriggerKind::Issue);
        assert_eq!(t.query, "42");

        let t = detect_trigger("nice :roc", 9).unwrap();
        assert_eq!(t.kind, TriggerKind::Emoji);
        assert_eq!(t.query, "roc");
        assert!(detect_trigger("note:", 5).is_none());

        let r = apply_completion("hi @ali", 3..7, "@alice ");
        assert_eq!(r.text, "hi @alice ");
        assert_eq!(r.selection, 10..10);
    }
}
