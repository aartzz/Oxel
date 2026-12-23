//! Formulas and diagrams in text, and the large view of a diagram.

use gpui_kit::{prelude::*, *};
use sync::{Drawing, Sketch};
use ui::{ActiveLook, Button, WindowExt, color};

use crate::{
    bits::{hstack, vstack},
    hub,
};

/// GitHub's formulas are a little larger than the text around them, because their letters are small.
const MATH_SIZE: f32 = 1.21;

/// A formula with letters that fit to text of `size`.
pub fn formula(tex: &str, display: bool, size: f32, hex: u32, cx: &App) -> Drawing {
    let size = (size * MATH_SIZE * 10.).round() as u32;
    let sketch = Sketch::Math { tex: tex.into(), display, size, color: rgb_of(hex) };
    hub(cx).read(cx).engine.drawing(&sketch)
}

pub fn diagram(source: &str, cx: &App) -> Drawing {
    let dark = cx.palette().dark;
    hub(cx).read(cx).engine.drawing(&Sketch::Mermaid { source: source.into(), dark })
}

/// A formula between words. Its line meets the one that the letters of the text stand on.
pub fn between_words(drawing: &Drawing, tex: &str, text_size: f32) -> Option<AnyElement> {
    let Drawing::Ready { file, width, height, below } = drawing else { return None };
    // The middle of a line of text is about a third of the letters' size above that line.
    let middle = text_size * 0.35;
    let (up, down) = (height - below - middle, below + middle);
    let half = up.max(down);
    Some(
        div()
            .id(SharedString::from(tex.to_string()))
            .flex_none()
            .max_w_full()
            .pt(px(half - up))
            .pb(px(half - down))
            .role(Role::Image)
            .aria_label(tex.to_string())
            .child(img(file.clone()).w(px(*width)).h(px(*height)).max_w_full().object_fit(ObjectFit::Contain))
            .into_any_element(),
    )
}

/// Holds the place while a picture is drawn, so the page moves little.
pub fn working(source: &str, cx: &App) -> AnyElement {
    let lines = source.lines().count().clamp(2, 12);
    let p = cx.palette();
    div().w_full().h(px(lines as f32 * 24.)).rounded(px(6.)).bg(color(p.bg_muted)).into_any_element()
}

pub fn open_large(source: String, window: &mut Window, cx: &mut App) {
    let size = window.viewport_size();
    let (width, height) = (f32::from(size.width) - 80., f32::from(size.height) - 200.);
    let view = cx.new(|cx| {
        cx.subscribe(&hub(cx).clone(), |_, _, change: &store::Change, cx| {
            if matches!(change, store::Change::Image(_)) {
                cx.notify();
            }
        })
        .detach();
        Large { source, zoom: None, room: (width - 48., height) }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Diagram").w(px(width)).child(view.clone()));
}

struct Large {
    source: String,
    /// `None` fits it into the room.
    zoom: Option<f32>,
    room: (f32, f32),
}

/// How large a picture shows so that all of it can be seen, at most at twice its size.
fn fitting((width, height): (f32, f32), room: (f32, f32)) -> f32 {
    (room.0 / width).min(room.1 / height).min(2.)
}

impl Render for Large {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (picture, zoom) = match diagram(&self.source, cx) {
            Drawing::Ready { file, width, height, .. } => {
                let zoom = self.zoom.unwrap_or_else(|| fitting((width, height), self.room));
                (img(file).flex_none().w(px(width * zoom)).h(px(height * zoom)).into_any_element(), zoom)
            }
            Drawing::Working => (div().child("Drawing…").into_any_element(), 1.),
            Drawing::Failed(why) => (div().child(format!("Oxel can't draw this: {why}.")).into_any_element(), 1.),
        };
        let step = |by: f32| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.zoom = Some((zoom * by).clamp(0.1, 8.));
                cx.notify();
            })
        };
        let source = self.source.clone();
        let bar = hstack(8.)
            .child(Button::new("smaller").small().label("−").tooltip("Zoom out").on_click(step(0.8)))
            .child(div().w(px(48.)).text_center().child(format!("{:.0}%", zoom * 100.)))
            .child(Button::new("larger").small().label("+").tooltip("Zoom in").on_click(step(1.25)))
            .child(Button::new("fit").small().label("Fit").on_click(cx.listener(|this, _, _, cx| {
                this.zoom = None;
                cx.notify();
            })))
            .child(div().flex_1())
            .child(
                Button::new("copy")
                    .small()
                    .label("Copy source")
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(source.clone()))),
            );
        vstack(12.).child(bar).child(
            div()
                .id("large")
                .w_full()
                .h(px(self.room.1))
                .rounded(px(6.))
                .bg(color(p.bg_default))
                .overflow_scroll()
                .child(div().flex().min_w_full().min_h_full().items_center().justify_center().child(picture)),
        )
    }
}

fn rgb_of(hex: u32) -> u32 {
    // Colors of the palette carry their opacity in the last byte.
    hex >> 8
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_large_diagram_fits_and_a_small_one_is_not_blown_up() {
        assert_eq!(fitting((2000., 500.), (1000., 600.)), 0.5);
        assert_eq!(fitting((500., 1200.), (1000., 600.)), 0.5);
        assert_eq!(fitting((50., 50.), (1000., 600.)), 2.);
    }
}
