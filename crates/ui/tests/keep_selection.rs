//! Selecting text in a scrolling list whose rows come and go.

use std::rc::Rc;

use core::prelude::v1::test;

use gpui_kit::{base::TextSelection, prelude::*, *};
use ui::{RichText, keep_selection};

const ROW: f32 = 20.;

struct Lines {
    list: ListState,
    /// Every third line is empty.
    count: usize,
}

fn line(i: usize) -> String {
    if i % 3 == 2 { String::new() } else { format!("line {i}") }
}

impl Render for Lines {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count = self.count;
        let rows = list(self.list.clone(), |i, _, _| {
            let text = SharedString::from(line(i));
            let rich = RichText {
                id: ("line", i).into(),
                order: i as u64,
                styled: StyledText::new(text.clone()),
                text,
                code: vec![],
                links: [].into(),
                on_link: Rc::new(|_, _, _, _| {}),
                copy: None,
            };
            div().w_full().h(px(ROW)).child(rich).into_any_element()
        });
        let between = Rc::new(move |from: u64, to: u64, _: &mut App| {
            assert!(to <= count as u64);
            (from + 1..to).map(|i| line(i as usize).into()).collect()
        });
        let rows = keep_selection("lines", between, rows.size_full());
        div().size_full().line_height(px(ROW)).child(rows)
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Lines>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
    });
    let mut lines = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Lines { list: ListState::new(300, ListAlignment::Top, px(40.)), count: 300 });
        lines = Some(view.clone());
        base::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(400.), px(200.)));
    cx.run_until_parked();
    (lines.unwrap(), cx)
}

fn at(row: f32) -> Point<Pixels> {
    point(px(300.), px(ROW * (row + 0.5)))
}

fn start(row: f32) -> Point<Pixels> {
    point(px(0.), px(ROW * (row + 0.5)))
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn scroll_to(lines: &Entity<Lines>, row: usize, cx: &mut VisualTestContext) {
    lines.update(cx, |this, _| this.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) }));
    frame(cx);
    frame(cx);
}

fn selected(cx: &mut VisualTestContext) -> String {
    cx.update(TextSelection::selected_text)
}

fn expected(rows: std::ops::RangeInclusive<usize>) -> String {
    rows.map(line).collect::<Vec<_>>().join("\n")
}

#[gpui::test]
fn a_selection_survives_scrolling_away_from_its_start(cx: &mut TestAppContext) {
    let (lines, cx) = open(cx);
    cx.simulate_mouse_down(start(1.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(4.), MouseButton::Left, Modifiers::default());
    assert_eq!(selected(cx), expected(1..=4), "with its empty line");
    // Still holding the button, far past the start.
    scroll_to(&lines, 200, cx);
    cx.simulate_mouse_move(at(3.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(3.), MouseButton::Left, Modifiers::default());
    assert_eq!(selected(cx), expected(1..=203));
    // Away from both ends, to either side, and back.
    for row in [100, 250, 0, 200] {
        scroll_to(&lines, row, cx);
        assert_eq!(selected(cx), expected(1..=203), "scrolled to {row}");
    }
}

#[gpui::test]
fn shift_click_reaches_back_to_a_start_out_of_view(cx: &mut TestAppContext) {
    let (lines, cx) = open(cx);
    scroll_to(&lines, 150, cx);
    cx.simulate_mouse_down(at(3.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(3.), MouseButton::Left, Modifiers::default());
    scroll_to(&lines, 10, cx);
    cx.simulate_mouse_down(start(0.), MouseButton::Left, Modifiers::shift());
    cx.simulate_mouse_up(start(0.), MouseButton::Left, Modifiers::shift());
    assert_eq!(selected(cx), expected(10..=153));
}

#[gpui::test]
fn a_new_click_starts_over(cx: &mut TestAppContext) {
    let (lines, cx) = open(cx);
    cx.simulate_mouse_down(start(1.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(4.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(4.), MouseButton::Left, Modifiers::default());
    scroll_to(&lines, 100, cx);
    cx.simulate_mouse_down(start(0.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(0.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(0.), MouseButton::Left, Modifiers::default());
    assert_eq!(selected(cx), "line 100");
}

#[gpui::test]
fn double_click_selects_a_word_and_triple_click_selects_the_paragraph(cx: &mut TestAppContext) {
    let (_lines, cx) = open(cx);
    let position = point(px(9.), px(ROW * 1.5));
    for (click_count, expected) in [(2, "line"), (3, "line 1")] {
        cx.simulate_event(MouseDownEvent {
            position,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
        assert_eq!(selected(cx), expected);
    }
}
