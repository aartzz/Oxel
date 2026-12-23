//! Remembers where the window was.

use std::{rc::Rc, time::Duration};

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use store::Store;

const KEY: &str = "window";
const NORMAL: (f32, f32) = (1240., 860.);
pub const SMALLEST: (f32, f32) = (760., 480.);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Frame {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    full_screen: bool,
    /// The screen's lasting name.
    screen: Option<String>,
}

fn name(display: &Rc<dyn PlatformDisplay>) -> Option<String> {
    display.uuid().ok().map(|id| id.to_string())
}

/// The saved place if it is still on the screen, which may have become smaller.
fn fit(frame: &Frame, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let within = |v: f32, least: f32, most: f32| if v.is_finite() { v.min(most).max(least) } else { least };
    let (sw, sh) = (screen.size.width.as_f32(), screen.size.height.as_f32());
    let (width, height) = (within(frame.width, SMALLEST.0, sw), within(frame.height, SMALLEST.1, sh));
    let (left, top) = (screen.origin.x.as_f32(), screen.origin.y.as_f32());
    // The title bar has to stay in reach. A window may hang over the sides a bit.
    let x = within(frame.x, left - width + 200., left + sw - 200.);
    let y = within(frame.y, top, top + sh - 80.);
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Where the window opens, and on which screen.
pub fn restore(store: &Store, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let saved: Option<Frame> = store.setting(KEY).ok().flatten();
    let Some(frame) = saved else {
        let normal = Bounds::centered(None, size(px(NORMAL.0), px(NORMAL.1)), cx);
        return (WindowBounds::Windowed(normal), None);
    };
    let same = cx.displays().into_iter().find(|d| frame.screen.is_some() && name(d) == frame.screen);
    let bounds = match (&same, cx.primary_display()) {
        (Some(display), _) => fit(&frame, display.visible_bounds()),
        // That screen is gone, so only the size still means something.
        (None, Some(display)) => {
            let size = fit(&frame, display.visible_bounds()).size;
            Bounds::centered(None, size, cx)
        }
        (None, None) => Bounds::centered(None, size(px(NORMAL.0), px(NORMAL.1)), cx),
    };
    let bounds = if frame.full_screen { WindowBounds::Fullscreen(bounds) } else { WindowBounds::Windowed(bounds) };
    (bounds, same.map(|d| d.id()))
}

/// Saves the place shortly after the window stops moving.
pub fn remember<V: 'static>(store: std::sync::Arc<Store>, window: &mut Window, cx: &mut Context<V>) {
    let mut waiting: Option<Task<()>> = None;
    cx.observe_window_bounds(window, move |_, window, cx| {
        let (bounds, full_screen) = match window.window_bounds() {
            WindowBounds::Fullscreen(bounds) => (bounds, true),
            WindowBounds::Windowed(bounds) | WindowBounds::Maximized(bounds) => (bounds, false),
        };
        let frame = Frame {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
            full_screen,
            screen: window.display(cx).as_ref().and_then(name),
        };
        let store = store.clone();
        let executor = cx.background_executor().clone();
        // Replacing the task stops the one before it.
        drop(waiting.replace(cx.background_spawn(async move {
            executor.timer(Duration::from_millis(400)).await;
            let _ = store.set_setting(KEY, &frame);
        })));
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn at(x: f32, y: f32, width: f32, height: f32) -> Frame {
        Frame { x, y, width, height, full_screen: false, screen: None }
    }

    #[test]
    fn a_window_always_opens_in_reach() {
        let screen = Bounds::new(point(px(0.), px(25.)), size(px(1512.), px(900.)));
        let bounds = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        assert_eq!(fit(&at(100., 80., 1240., 800.), screen), bounds(100., 80., 1240., 800.));
        // Came from a larger screen.
        assert_eq!(fit(&at(2000., 1500., 2400., 1400.), screen), bounds(1312., 845., 1512., 900.));
        // Hangs over the left side, above the menu bar, or is nonsense.
        assert_eq!(fit(&at(-300., -50., 1000., 600.), screen), bounds(-300., 25., 1000., 600.));
        assert_eq!(fit(&at(f32::NAN, 0., 5., f32::INFINITY), screen), bounds(-560., 25., 760., 480.));
    }
}
