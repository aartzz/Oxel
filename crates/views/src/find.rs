//! Find in page: one bar, one trait, and Unicode-safe case-insensitive matching.

use std::{ops::Range, rc::Rc};

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, Octicon, Palette, Small, color, octicon};

use crate::bits::{hstack, icon_button};

gpui_kit::actions!(find, [Open, Next, Previous, Close]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![
        key("cmd-f", Open, Some("Findable"), "Find in page", "Find"),
        key("cmd-g", Next, Some("Findable"), "Next match", "Find"),
        key("cmd-shift-g", Previous, Some("Findable"), "Previous match", "Find"),
        key("escape", Close, Some("FindBar"), "Close find", "Find"),
        // Pages have Esc for their fields too. This one is about the field of the bar.
        key("escape", Close, Some("FindBar > Input"), "Close find", "Find"),
    ]
}

/// Callback that opens or loads what a search left out, run only on click.
pub type OpenLeftOut = Rc<dyn Fn(&mut Window, &mut App)>;

/// Something the current search didn't look into (folded comments, hidden middle, closed `<details>`),
/// and the click that reveals it.
pub struct LeftOut {
    pub text: SharedString,
    pub action: SharedString,
    pub open: OpenLeftOut,
}

/// Shared state of a find-in-page bar.
pub struct Find {
    pub open: bool,
    pub input: Entity<InputState>,
    pub count: usize,
    pub current: usize,
    /// Lowercased query, updated only when the field changes so `render` stays cheap.
    needle: String,
    /// True while a background search (such as an Actions log) is running.
    pub searching: bool,
    /// Always visible in a toolbar rather than toggled open and closed.
    always_open: bool,
}

impl Find {
    pub fn new<V: Findable>(placeholder: &'static str, window: &mut Window, cx: &mut Context<V>) -> Self {
        Self::build(placeholder, false, window, cx)
    }

    pub fn always_open<V: Findable>(placeholder: &'static str, window: &mut Window, cx: &mut Context<V>) -> Self {
        Self::build(placeholder, true, window, cx)
    }

    fn build<V: Findable>(
        placeholder: &'static str,
        always_open: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => update(this, cx),
            InputEvent::PressEnter { shift, .. } => step(this, !*shift, cx),
            _ => {}
        })
        .detach();
        Self { open: always_open, input, count: 0, current: 0, needle: String::new(), searching: false, always_open }
    }

    /// Lowercased query currently in the field.
    pub fn needle(&self) -> &str {
        &self.needle
    }

    /// Lowercased query when the bar is open and non-empty.
    pub fn active_needle(&self) -> Option<&str> {
        (self.open && !self.needle.is_empty()).then_some(self.needle.as_str())
    }

    /// Updates count and current index after an asynchronous search finishes.
    pub fn set_results(&mut self, count: usize, current: usize) {
        self.searching = false;
        self.count = count;
        self.current = if count == 0 { 0 } else { current.min(count - 1) };
    }

    /// Clears count and current index without changing the input text.
    pub fn clear_results(&mut self) {
        self.searching = false;
        self.count = 0;
        self.current = 0;
    }

    fn status_text(&self) -> Option<String> {
        if self.needle.is_empty() {
            None
        } else if self.searching {
            Some("…".into())
        } else if self.count == 0 {
            Some("No matches".into())
        } else {
            Some(format!("{} of {}", self.current + 1, self.count))
        }
    }
}

/// A view that can be searched with the shared find bar.
pub trait Findable: Render + Sized {
    fn find(&mut self) -> &mut Find;

    /// Looks for `needle` (already lowercase) and returns the number of matches.
    /// When called on a content change, may update `self.find().current` to keep the same match.
    fn look(&mut self, needle: &str, cx: &mut Context<Self>) -> usize;

    /// Scrolls to match `index` and marks it.
    fn go(&mut self, index: usize, cx: &mut Context<Self>);

    /// What isn't loaded or is folded, and what opens it when clicked.
    fn left_out(&self, _cx: &Context<Self>) -> Option<LeftOut> {
        None
    }

    /// Gives the keyboard back to the page when the find bar closes.
    fn give_back_focus(&self, _window: &mut Window, _cx: &mut App) {}
}

/// Opens the find bar, focuses its field, and selects its text.
pub fn open<T: Findable>(this: &mut T, window: &mut Window, cx: &mut Context<T>) {
    let was_open = this.find().open;
    this.find().open = true;
    let input = this.find().input.clone();
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.select_all(window, cx);
    });
    if !was_open && !this.find().needle.is_empty() {
        let needle = this.find().needle.clone();
        let count = this.look(&needle, cx);
        let searching = this.find().searching;
        this.find().count = count;
        if count > 0 && !searching {
            let cur = this.find().current.min(count - 1);
            this.find().current = cur;
            this.go(cur, cx);
        }
    }
    cx.notify();
}

/// Closes the find bar (unless always visible) and gives the keyboard back to the page.
pub fn close<T: Findable>(this: &mut T, window: &mut Window, cx: &mut Context<T>) -> bool {
    let find = this.find();
    if !find.open && !find.always_open {
        return false;
    }
    if !find.always_open {
        find.open = false;
    }
    this.give_back_focus(window, cx);
    cx.notify();
    true
}

/// Runs a search after the input text changed.
pub fn update<T: Findable>(this: &mut T, cx: &mut Context<T>) {
    let needle = this.find().input.read(cx).value().to_lowercase();
    {
        let find = this.find();
        find.needle = needle.clone();
        find.current = 0;
        find.searching = false;
    }
    if needle.is_empty() {
        this.find().count = 0;
        this.look("", cx);
        cx.notify();
        return;
    }
    let count = this.look(&needle, cx);
    let searching = this.find().searching;
    let find = this.find();
    find.count = count;
    find.current = 0;
    if count > 0 && !searching {
        this.go(0, cx);
    }
    cx.notify();
}

/// Re-runs the current search after the page's content changed, keeping the current match if still present.
pub fn refresh<T: Findable>(this: &mut T, cx: &mut Context<T>) {
    let Some(needle) = this.find().active_needle().map(str::to_string) else {
        this.find().clear_results();
        return;
    };
    let count = this.look(&needle, cx);
    let find = this.find();
    if !find.searching {
        find.count = count;
        find.current = if count == 0 { 0 } else { find.current.min(count - 1) };
    }
    cx.notify();
}

/// Moves to the next or previous match, wrapping around.
pub fn step<T: Findable>(this: &mut T, forward: bool, cx: &mut Context<T>) {
    let (open, count, current) = {
        let find = this.find();
        (find.open, find.count, find.current)
    };
    if !open || count == 0 {
        return;
    }
    let next = if forward { (current + 1) % count } else { (current + count - 1) % count };
    this.find().current = next;
    this.go(next, cx);
    cx.notify();
}

/// Returns the index of `old` in `new`, or `0` if it is no longer there.
pub fn keep_current<T: PartialEq>(old: Option<&T>, new: &[T]) -> usize {
    old.and_then(|item| new.iter().position(|x| x == item)).unwrap_or(0)
}

/// Draws the standard find bar above a page's content.
pub fn bar<T: Findable>(this: &mut T, label: &'static str, cx: &mut Context<T>) -> impl IntoElement {
    let p = cx.palette();
    let left_out = this.left_out(cx);
    let (input, status) = {
        let find = this.find();
        (find.input.clone(), find.status_text())
    };
    hstack(8.)
        .key_context("FindBar")
        .flex_none()
        .px(px(12.))
        .py(px(6.))
        .bg(color(p.bg_muted))
        .border_b_1()
        .border_color(color(p.border_default))
        .child(div().w(px(260.)).child(Input::new(&input).aria_label(label).small()))
        .children(status.map(|text| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)))
        .child(
            icon_button("find-prev", Octicon::ChevronUp, "Previous match", p)
                .on_click(cx.listener(|this, _, _, cx| step(this, false, cx))),
        )
        .child(
            icon_button("find-next", Octicon::ChevronDown, "Next match", p)
                .on_click(cx.listener(|this, _, _, cx| step(this, true, cx))),
        )
        .child(icon_button("find-close", Octicon::X, "Close find", p).on_click(cx.listener(|this, _, window, cx| {
            close(this, window, cx);
        })))
        .child(div().flex_1())
        .when_some(left_out, |d, left| {
            let open = left.open;
            d.child(
                hstack(6.).flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(left.text).child(
                    Button::new("find-left-out")
                        .link()
                        .xsmall()
                        .label(left.action)
                        .on_click(move |_, window, cx| open(window, cx)),
                ),
            )
        })
}

/// Draws an always-visible find field inside an existing toolbar (such as Actions logs).
pub fn inline_bar<T: Findable>(
    this: &mut T,
    label: &'static str,
    suffix: Option<&str>,
    cx: &mut Context<T>,
) -> impl IntoElement {
    let p = cx.palette();
    let (input, status) = {
        let find = this.find();
        let status = find.status_text().map(|s| match suffix {
            Some(extra) => format!("{s}{extra}"),
            None => s,
        });
        (find.input.clone(), status)
    };
    hstack(6.)
        .key_context("FindBar")
        .flex_none()
        .child(div().w(px(280.)).child(
            Input::new(&input).small().prefix(octicon(Octicon::Search, p.fg_muted)).aria_label(label).cleanable(true),
        ))
        .when_some(status, |d, count| {
            d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(count))
                .child(
                    icon_button("log-previous", Octicon::ChevronUp, "Previous match", p)
                        .on_click(cx.listener(|this, _, _, cx| step(this, false, cx))),
                )
                .child(
                    icon_button("log-next", Octicon::ChevronDown, "Next match", p)
                        .on_click(cx.listener(|this, _, _, cx| step(this, true, cx))),
                )
        })
}

/// Non-overlapping case-insensitive occurrences of `needle` (already lowercase) in `haystack`.
/// Every returned range lies on valid UTF-8 character boundaries of `haystack`, even when
/// lowercasing changes byte length (such as `İ` or `ẞ`).
pub fn matches(haystack: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.is_empty() || haystack.is_empty() {
        return vec![];
    }
    if haystack.is_ascii() {
        if !needle.is_ascii() {
            return vec![];
        }
        let lower = haystack.to_ascii_lowercase();
        return lower.match_indices(needle).map(|(at, m)| at..at + m.len()).collect();
    }
    let mut lower = String::with_capacity(haystack.len());
    let mut starts = Vec::with_capacity(haystack.len());
    let mut ends = Vec::with_capacity(haystack.len());
    for (orig_start, ch) in haystack.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lc in ch.to_lowercase() {
            lower.push(lc);
        }
        starts.resize(lower.len(), orig_start);
        ends.resize(lower.len(), orig_end);
    }
    let mut out = Vec::new();
    let mut last_end = 0;
    for (at, m) in lower.match_indices(needle) {
        let end_idx = at + m.len();
        if end_idx == 0 {
            continue;
        }
        let orig_start = starts[at];
        let orig_end = ends[end_idx - 1];
        if orig_start >= last_end && orig_start < orig_end {
            out.push(orig_start..orig_end);
            last_end = orig_end;
        }
    }
    out
}

/// Highlight styles for every match of `needle` in `text`, with `current` emphasized.
pub fn highlights(
    text: &str,
    needle: &str,
    current: Option<usize>,
    p: &Palette,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let normal = HighlightStyle { background_color: Some(color(p.bg_attention_muted)), ..Default::default() };
    let active = HighlightStyle {
        background_color: Some(color(p.bg_attention_emphasis)),
        color: Some(color(p.fg_on_emphasis)),
        ..Default::default()
    };
    matches(text, needle)
        .into_iter()
        .enumerate()
        .map(|(i, range)| (range, if current == Some(i) { active } else { normal }))
        .collect()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn matching_ignores_case_and_respects_unicode_boundaries() {
        assert_eq!(matches("Hello HELLO hello", "hello"), vec![0..5, 6..11, 12..17]);
        assert!(matches("hello", "").is_empty());

        // `ẞ` (3 bytes) lowercases to `ß` (2 bytes); following bytes keep their true offsets.
        let s = "STRAẞE straße";
        let hits = matches(s, &"ẞ".to_lowercase());
        assert_eq!(hits.len(), 2);
        assert_eq!(&s[hits[0].clone()], "ẞ");
        assert_eq!(&s[hits[1].clone()], "ß");
        let e_hits = matches(s, "e");
        assert_eq!(e_hits.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>(), vec!["E", "e"]);

        // `İ` (2 bytes) lowercases to `i\u{307}` (3 bytes); both `İ` and letters after it stay on char boundaries.
        let city = "İstanbul i b";
        let i_hits = matches(city, "i");
        assert_eq!(i_hits.iter().map(|r| &city[r.clone()]).collect::<Vec<_>>(), vec!["İ", "i"]);
        let b_hits = matches(city, "b");
        assert_eq!(b_hits.iter().map(|r| &city[r.clone()]).collect::<Vec<_>>(), vec!["b", "b"]);
        for r in i_hits.iter().chain(&b_hits) {
            assert!(city.is_char_boundary(r.start) && city.is_char_boundary(r.end));
        }
    }

    #[test]
    fn matching_is_non_overlapping() {
        assert_eq!(matches("aaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(matches("abababa", "aba"), vec![0..3, 4..7]);
    }

    #[test]
    fn keep_current_preserves_item_or_resets_to_zero() {
        assert_eq!(keep_current(Some(&20), &[10, 20, 30]), 1);
        assert_eq!(keep_current(Some(&20), &[5, 10, 20, 30]), 2);
        assert_eq!(keep_current(Some(&99), &[10, 20, 30]), 0);
        assert_eq!(keep_current(None, &[10, 20]), 0);
    }

    struct DummyPage {
        find: Find,
        lines: Vec<String>,
        hits: Vec<usize>,
        visited: Vec<usize>,
        focus: FocusHandle,
    }

    impl Findable for DummyPage {
        fn find(&mut self) -> &mut Find {
            &mut self.find
        }

        fn look(&mut self, needle: &str, _cx: &mut Context<Self>) -> usize {
            let prev = self.hits.get(self.find.current).copied();
            self.hits = self
                .lines
                .iter()
                .enumerate()
                .filter_map(|(i, l)| (!matches(l, needle).is_empty()).then_some(i))
                .collect();
            self.find.current = keep_current(prev.as_ref(), &self.hits);
            self.hits.len()
        }

        fn go(&mut self, index: usize, _cx: &mut Context<Self>) {
            if let Some(&line) = self.hits.get(index) {
                self.visited.push(line);
            }
        }

        fn give_back_focus(&self, window: &mut Window, cx: &mut App) {
            self.focus.clone().focus(window, cx);
        }
    }

    impl Render for DummyPage {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("dummy")
                .key_context("Findable")
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &Close, window, cx| {
                    close(this, window, cx);
                }))
                .when(self.find.open, |d| d.child(bar(self, "Find", cx)))
        }
    }

    #[gpui_kit::test]
    fn step_wraps_around_and_close_gives_keyboard_back(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
            crate::bind_keys(cx);
        });
        let window = cx.add_window(|window, cx| DummyPage {
            find: Find::new("Find…", window, cx),
            lines: vec!["one foo".into(), "two".into(), "three FOO".into(), "four foo".into()],
            hits: vec![],
            visited: vec![],
            focus: cx.focus_handle(),
        });
        cx.run_until_parked();

        window
            .update(cx, |page, window, cx| {
                open(page, window, cx);
                assert!(page.find.open);
                assert!(page.find.input.read(cx).focus_handle(cx).is_focused(window));
                page.find.input.update(cx, |input, cx| input.set_value("foo", window, cx));
                update(page, cx);
                assert_eq!(page.find.count, 3);
                assert_eq!(page.find.current, 0);
                assert_eq!(page.visited, vec![0]);

                // Step forward through all matches and wrap back to 0.
                step(page, true, cx);
                assert_eq!(page.find.current, 1);
                step(page, true, cx);
                assert_eq!(page.find.current, 2);
                step(page, true, cx);
                assert_eq!(page.find.current, 0);

                // Step backward wraps from 0 to last.
                step(page, false, cx);
                assert_eq!(page.find.current, 2);
                assert_eq!(page.visited, vec![0, 2, 3, 0, 3]);

                // Content changes before current match: current match (line 3 -> now line 4) stays current.
                page.lines.insert(0, "zero foo".into());
                page.hits = vec![0, 2, 3]; // old indices before refresh
                page.find.current = 2; // pointing at line 3 -> after insert, line 4; test keep_current on unchanged line:
                page.lines.remove(0);
                page.lines.push("five foo".into());
                refresh(page, cx);
                assert_eq!(page.find.count, 4);
                assert_eq!(page.find.current, 2);

                // Closing gives keyboard focus back to the page.
                assert!(close(page, window, cx));
                assert!(!page.find.open);
                assert!(page.focus.is_focused(window));
            })
            .unwrap();
    }
}
