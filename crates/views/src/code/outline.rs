//! The symbols of a file: the panel on the right, and the names that stay at the top of long blocks.

use std::{ops::Range, sync::Arc};

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Input, InputEvent, InputState, Octicon, Scrollbar, Small, Symbol, SymbolKind, color, octicon};

use super::{file::FileView, uses::Uses};
use crate::{
    bits::{hstack, icon_button, row_height, vstack},
    hub,
};

/// Whether the panel shows, for all files.
const PANEL: &str = "symbols_panel";
const WIDTH: f32 = 280.;
/// Lines of code need more room than names.
const USES_WIDTH: f32 = 340.;
/// In a narrower window the panel lies over the code, and only once the user opens it.
const NARROW: f32 = 1_000.;
/// So many names stay at the top at most.
const STAY: usize = 5;

pub(super) struct Outline {
    pub symbols: Arc<Vec<Symbol>>,
    /// The symbols that fit what is typed.
    shown: Vec<usize>,
    pub input: Entity<InputState>,
    open: bool,
    /// Opened in a narrow window or by a click on a name, for this page only.
    pub over: bool,
    scroll: UniformListScrollHandle,
    /// A symbol the user went to, with the first line on screen after that. Near the end of a file it can't get to
    /// the top, and is still the current one.
    picked: Option<(usize, Option<usize>)>,
    /// The current symbol when the list was last drawn, which the list follows.
    current: Option<usize>,
    /// Where a name is defined and used, instead of the list.
    pub uses: Option<Uses>,
    finding: Option<Task<()>>,
}

impl Outline {
    pub fn new(window: &mut Window, cx: &mut Context<FileView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter symbols"));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.outline.arrange(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                if let Some(first) = this.outline.shown.first() {
                    this.go_to_symbol(*first, window, cx);
                }
            }
            _ => {}
        })
        .detach();
        let open = hub(cx).read(cx).store.setting(PANEL).ok().flatten().unwrap_or(true);
        Self {
            symbols: Arc::default(),
            shown: vec![],
            input,
            open,
            over: false,
            scroll: UniformListScrollHandle::new(),
            picked: None,
            current: None,
            uses: None,
            finding: None,
        }
    }

    /// Forgets the symbols, for another file or newer text.
    pub fn clear(&mut self) {
        self.symbols = Arc::default();
        self.shown.clear();
        (self.picked, self.current, self.finding, self.uses) = (None, None, None, None);
    }

    fn arrange(&mut self, cx: &App) {
        self.shown = fitting(&self.symbols, &self.input.read(cx).value());
    }
}

/// The symbols with all typed words in their names.
fn fitting(symbols: &[Symbol], typed: &str) -> Vec<usize> {
    let typed = typed.to_lowercase();
    let words: Vec<_> = typed.split_whitespace().collect();
    let fits = |s: &Symbol| {
        let name = s.name.to_lowercase();
        words.iter().all(|w| name.contains(w))
    };
    (0..symbols.len()).filter(|i| fits(&symbols[*i])).collect()
}

/// The symbols whose names stay above the code when `top` is the first line on screen. Each name covers a line, so
/// it only stays while its block goes on below it.
fn staying(symbols: &[Symbol], top: usize) -> Vec<usize> {
    let mut stay: Vec<usize> = vec![];
    while stay.len() < STAY {
        let line = top + stay.len();
        let around = ui::symbols_around(symbols, line);
        let mut above = around.into_iter().filter(|i| symbols[*i].line < line);
        // Two names on one line need only one row.
        match above.find(|i| stay.last().is_none_or(|last| symbols[*i].line > symbols[*last].line)) {
            Some(next) => stay.push(next),
            None => break,
        }
    }
    stay
}

/// The symbol a line belongs to: the innermost around it, or the last one before it.
fn symbol_at(symbols: &[Symbol], line: usize) -> Option<usize> {
    let around = ui::symbols_around(symbols, line).pop();
    around.or_else(|| symbols.partition_point(|s| s.lines.start <= line).checked_sub(1))
}

/// The color of a kind's word.
pub(super) fn tint(kind: SymbolKind, p: &ui::Palette) -> u32 {
    match kind {
        SymbolKind::Function | SymbolKind::Method | SymbolKind::Macro => p.prettylights_syntax_entity,
        SymbolKind::Constant | SymbolKind::Field => p.prettylights_syntax_constant,
        SymbolKind::Heading => p.fg_muted,
        _ => p.prettylights_syntax_variable,
    }
}

fn is_narrow(window: &Window) -> bool {
    window.viewport_size().width < px(NARROW)
}

impl FileView {
    pub(super) fn find_symbols(&mut self, cx: &mut Context<Self>) {
        self.outline.clear();
        self.has_names = false;
        let Some(lang) = ui::language(&self.path).filter(|lang| ui::has_symbols(lang)) else { return };
        let Some(raw) = self.raw.clone() else { return };
        // Prose has words, not names.
        self.has_names = lang != "markdown";
        let work = cx.background_spawn(async move { ui::symbols(lang, &raw) });
        // Another file ends this one's work.
        self.outline.finding = Some(cx.spawn(async move |this, cx| {
            let symbols = Arc::new(work.await);
            let _ = this.update(cx, |this, cx| {
                this.outline.symbols = symbols;
                this.outline.arrange(cx);
                cx.notify();
            });
        }));
    }

    fn shows_code(&self) -> bool {
        self.raw.is_some() && !self.preview_mode && !self.lines.is_empty()
    }

    pub(super) fn has_panel(&self) -> bool {
        self.shows_code() && (!self.outline.symbols.is_empty() || self.outline.uses.is_some())
    }

    pub(super) fn panel_open(&self, window: &Window) -> bool {
        self.has_panel() && (self.outline.over || self.outline.open && !is_narrow(window))
    }

    pub(super) fn set_panel(&mut self, open: bool, window: &Window, cx: &mut Context<Self>) {
        self.outline.over = open && is_narrow(window);
        if !open {
            self.outline.uses = None;
        }
        if !is_narrow(window) && self.outline.open != open {
            self.outline.open = open;
            let _ = hub(cx).read(cx).store.set_setting(PANEL, &open);
        }
        cx.notify();
    }

    /// Chooses the line of a symbol and puts it at the top, below the names that stay there.
    pub(super) fn go_to_symbol(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(symbol) = self.outline.symbols.get(index) else { return };
        let line = symbol.line.min(self.lines.len().saturating_sub(1));
        self.selection = Some((line + 1, line + 1));
        let above = symbol.depth.min(STAY);
        self.reveal_line_at_top(line, above);
        self.outline.picked = Some((index, None));
        if is_narrow(window) {
            self.outline.over = false;
        }
        // The list scrolls while it's drawn, so the first line is only known after that.
        cx.on_next_frame(window, move |this, _, cx| {
            if this.outline.picked == Some((index, None)) {
                this.outline.picked = Some((index, Some(this.top_line(cx))));
                cx.notify();
            }
        });
        cx.notify();
    }

    fn current_symbol(&self, cx: &App) -> Option<usize> {
        let top = self.top_line(cx);
        match self.outline.picked {
            Some((index, at)) if at.is_none_or(|at| at == top) => Some(index),
            _ => symbol_at(&self.outline.symbols, top + staying(&self.outline.symbols, top).len()),
        }
    }

    /// The names of the blocks that began above the first line on screen.
    pub(super) fn names_on_top(&self, cx: &mut Context<Self>) -> Option<Div> {
        let symbols = &self.outline.symbols;
        let stay = staying(symbols, self.top_line(cx));
        if stay.is_empty() {
            return None;
        }
        let p = cx.palette();
        let rows = stay.into_iter().filter_map(|index| {
            let symbol = &symbols[index];
            let row = self.name_row(symbol.line, cx)?;
            Some(
                row.id(("stays", index))
                    .role(Role::Button)
                    .aria_label(format!("Go to {}", symbol.name))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.bg_muted)))
                    .on_click(cx.listener(move |this, _, window, cx| this.go_to_symbol(index, window, cx))),
            )
        });
        let rows: Vec<_> = rows.collect();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .occlude()
                .bg(color(p.bg_default))
                .border_b_1()
                .border_color(color(p.border_default))
                .shadow_sm()
                .children(rows),
        )
    }

    pub(super) fn symbols_button(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.has_panel() {
            return None;
        }
        let p = cx.palette();
        let open = self.panel_open(window);
        let says = if open { "Close symbols panel" } else { "Open symbols panel" };
        Some(
            icon_button("toggle-symbols", Octicon::CodeSquare, says, p)
                .when(open, |d| d.bg(color(p.control_transparent_bg_selected)))
                .tooltip(move |w, cx| ui::Tooltip::new(says).build(w, cx))
                .on_click(cx.listener(move |this, _, window, cx| this.set_panel(!open, window, cx))),
        )
    }

    pub(super) fn side_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.panel_open(window) {
            return None;
        }
        let p = cx.palette();
        let narrow = is_narrow(window);
        let inside = match self.outline.uses.is_some() {
            true => self.uses_list(cx),
            false => self.symbol_list(cx),
        };
        Some(
            vstack(0.)
                .id("symbols-panel")
                .w(px(if self.outline.uses.is_some() { USES_WIDTH } else { WIDTH }))
                .flex_none()
                .h_full()
                .bg(color(p.bg_default))
                .border_l_1()
                .border_color(color(p.border_default))
                // Over the code, it takes the clicks and the scrolling.
                .when(narrow, |d| d.absolute().top_0().right_0().occlude().shadow_lg())
                .child(inside)
                .into_any_element(),
        )
    }

    pub(super) fn panel_head(&self, title: impl IntoElement, cx: &mut Context<Self>) -> Div {
        hstack(8.)
            .flex_none()
            .h(px(40.))
            .pl(px(12.))
            .pr(px(6.))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                icon_button("close-symbols", Octicon::X, "Close symbols panel", cx.palette())
                    .on_click(cx.listener(|this, _, window, cx| this.set_panel(false, window, cx))),
            )
    }

    fn symbol_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let current = self.current_symbol(cx);
        if self.outline.current != current {
            self.outline.current = current;
            if let Some(row) = self.outline.shown.iter().position(|i| Some(*i) == current) {
                self.outline.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
        }
        // Without a field that narrows the list, names are moved in by what they are inside of.
        let nested = self.outline.input.read(cx).value().trim().is_empty();
        let draw = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            range.map(|row| this.symbol_row(row, nested, cx)).collect::<Vec<_>>()
        });
        let count = self.outline.shown.len();
        let rows = uniform_list("symbol-rows", count, draw).track_scroll(&self.outline.scroll).size_full();
        let none =
            div().p(px(12.)).text_size(px(12.)).text_color(color(p.fg_muted)).child("No symbol has this in its name.");
        vstack(0.)
            .size_full()
            .child(self.panel_head("Symbols", cx))
            .child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .pb(px(8.))
                    .child(Input::new(&self.outline.input).aria_label("Filter symbols").small()),
            )
            .child(match count {
                0 => none.into_any_element(),
                _ => div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(rows)
                    .child(Scrollbar::vertical(&self.outline.scroll))
                    .into_any_element(),
            })
            .into_any_element()
    }

    fn symbol_row(&self, row: usize, nested: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(&index) = self.outline.shown.get(row) else { return div().into_any_element() };
        let Some(symbol) = self.outline.symbols.get(index) else { return div().into_any_element() };
        let p = cx.palette();
        let current = self.outline.current == Some(index);
        let depth = if nested { symbol.depth.min(8) } else { 0 };
        let word = symbol.kind.word();
        hstack(8.)
            .id(("symbol", index))
            .role(Role::Link)
            .aria_label(format!("{word} {}", symbol.name).trim().to_string())
            .aria_selected(current)
            .w_full()
            .h(row_height(30., 24., cx))
            .pl(px(12. + depth as f32 * 14.))
            .pr(px(12.))
            .cursor_pointer()
            .text_size(px(12.))
            .when(current, |d| d.bg(color(p.control_transparent_bg_selected)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, _, window, cx| this.go_to_symbol(index, window, cx)))
            .when(!word.is_empty(), |d| d.child(kind_word(symbol.kind, cx)))
            .when(word.is_empty(), |d| d.child(octicon(Octicon::Hash, p.fg_muted).size(px(12.))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(current, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(symbol.name.clone()),
            )
            .into_any_element()
    }
}

pub(super) fn kind_word(kind: SymbolKind, cx: &App) -> Div {
    div()
        .flex_none()
        .font_family(cx.look().code_font.clone())
        .text_size(px(11.))
        .text_color(color(tint(kind, cx.palette())))
        .child(kind.word())
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    const CODE: &str =
        "struct A;\n\nimpl A {\n    fn one() {\n        1;\n        2;\n    }\n\n    fn two() {}\n}\n\nfn three() {}\n";

    fn names(symbols: &[Symbol], found: &[usize]) -> Vec<String> {
        found.iter().map(|i| symbols[*i].name.clone()).collect()
    }

    #[test]
    fn names_stay_while_their_block_goes_on_below_them() {
        let symbols = ui::symbols("rust", CODE);
        let stay = |top| names(&symbols, &staying(&symbols, top)).len();
        let deepest = symbols.iter().find(|s| s.name == "one").unwrap().depth;
        assert_eq!(stay(0), 0);
        // The line of a block's own name needs no other.
        assert_eq!(staying(&symbols, 2).len(), 0);
        assert_eq!(names(&symbols, &staying(&symbols, 4)).last().map(String::as_str), Some("one"));
        assert_eq!(stay(4), deepest + 1);
        assert_eq!(stay(11), 0);
    }

    #[test]
    fn the_current_symbol_is_the_innermost_or_the_one_before() {
        let symbols = ui::symbols("rust", CODE);
        let at = |line| symbol_at(&symbols, line).map(|i| symbols[i].name.as_str());
        assert_eq!((at(0), at(5), at(11)), (Some("A"), Some("one"), Some("three")));
        assert_eq!(at(10), at(8));
        assert_eq!(symbol_at(&[], 3), None);
    }

    #[test]
    fn a_name_is_found_by_its_parts() {
        let symbols = ui::symbols("rust", CODE);
        assert_eq!(names(&symbols, &fitting(&symbols, "T")), ["two", "three"]);
        assert_eq!(names(&symbols, &fitting(&symbols, "ee th")), ["three"]);
        assert_eq!(fitting(&symbols, " ").len(), symbols.len());
    }
}
