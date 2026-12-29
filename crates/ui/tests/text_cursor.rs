//! The pointer's shape over text that can be selected.

use std::rc::Rc;

use core::prelude::v1::test;

use gpui_kit::{prelude::*, *};
use ui::{RichText, hand_over_text};

const ROW: f32 = 20.;

/// A line of text with a link at its start, the same inside a button, and nothing below.
struct Page;

fn rich(id: &'static str, order: u64) -> RichText {
    let text = SharedString::from("link and then some words");
    RichText {
        id: id.into(),
        order,
        styled: StyledText::new(text.clone()),
        text,
        code: vec![],
        links: [(0..4, "https://example.com".into())].into(),
        on_link: Rc::new(|_, _, _, _| {}),
        copy: None,
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let button = div().id("button").relative().h(px(ROW)).cursor_pointer().on_click(|_, _, _| {});
        div()
            .size_full()
            .line_height(px(ROW))
            .child(div().h(px(ROW)).child(rich("plain", 0)))
            .child(button.child(rich("inside", 1)).child(hand_over_text()))
    }
}

/// The shape after moving to a place, without asking for a new frame: moving has to be enough.
fn over(x: f32, row: f32, cx: &mut VisualTestContext) -> String {
    cx.simulate_mouse_move(point(px(x), px(ROW * (row + 0.5))), None, Modifiers::default());
    cx.run_until_parked();
    // GPUI has no other public way to read it.
    let state = cx.cx.update(|cx| cx.debug_state());
    let shape = &state["windows"][0]["cursor_style"];
    shape.as_str().unwrap_or("none").to_string()
}

#[gpui::test]
fn text_has_the_text_cursor_and_links_the_hand(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Page);
        base::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(400.), px(200.)));
    cx.run_until_parked();
    assert_eq!(over(100., 0., cx), "IBeam", "text");
    assert_eq!(over(5., 0., cx), "PointingHand", "a link, reached from the text beside it");
    assert_eq!(over(100., 0., cx), "IBeam", "and back");
    assert_eq!(over(100., 1., cx), "PointingHand", "text inside a button");
    assert_eq!(over(100., 5., cx), "none", "no text");
}

#[gpui::test]
fn dragging_over_a_link_selects_instead_of_opening(cx: &mut TestAppContext) {
    use std::cell::Cell;
    struct LinkPage(Rc<Cell<usize>>);
    impl Render for LinkPage {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let opens = self.0.clone();
            let text = RichText::plain("link-drag", 0, "link and words").with_links(
                Rc::from([(0..4, "https://example.com".into())]),
                Rc::new(move |_, _, _, _| opens.set(opens.get() + 1)),
            );
            div().size_full().line_height(px(ROW)).child(div().h(px(ROW)).child(text))
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
    });
    let opens = Rc::new(Cell::new(0));
    let seen = opens.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|_| LinkPage(seen.clone()));
        base::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(400.), px(200.)));
    cx.run_until_parked();
    // Drag > 3 pt starting on the link selects text and does not open it.
    cx.simulate_mouse_down(point(px(4.), px(ROW * 0.5)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(point(px(28.), px(ROW * 0.5)), Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(point(px(28.), px(ROW * 0.5)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(opens.get(), 0, "drag must not fire on_link");
    // Simple click opens it once.
    cx.simulate_mouse_down(point(px(4.), px(ROW * 0.5)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(point(px(4.), px(ROW * 0.5)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(opens.get(), 1, "click must fire on_link once");
}
