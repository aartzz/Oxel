//! Two-finger sideways trackpad swipe to step back and forward inside the active tab.
//!
//! GPUI emits `ScrollEvent`s with `touch_phase` for trackpad gestures on macOS, but maps
//! `Changed`, `Cancelled`, and momentum events alike to `TouchPhase::Moved`. So a gesture
//! only arms on `TouchPhase::Started` with precise deltas, resets after a short idle gap,
//! and refuses to start if a horizontal scroll area sits under the pointer (even at its edge).

use std::time::{Duration, Instant};

use gpui_kit::{ScrollEvent, TouchPhase, px};

/// Horizontal distance (in points) required to commit a back/forward navigation.
pub const THRESHOLD: f32 = 84.;
/// Idle gap after which a lingering `Moved` event is treated as cancelled/momentum rather than active.
const IDLE_RESET: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwipeStep {
    Back,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwipeIndicator {
    pub direction: SwipeStep,
    /// `0.0..=1.0` progress toward committing the swipe.
    pub progress: f32,
}

#[derive(Default)]
pub struct SwipeState {
    armed: bool,
    locked_horizontal: bool,
    blocked: bool,
    dx: f32,
    dy: f32,
    last: Option<Instant>,
}

impl SwipeState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn indicator(&self) -> Option<SwipeIndicator> {
        if !self.armed || !self.locked_horizontal || self.blocked {
            return None;
        }
        let direction = if self.dx > 0. {
            SwipeStep::Back
        } else if self.dx < 0. {
            SwipeStep::Forward
        } else {
            return None;
        };
        let progress = (self.dx.abs() / THRESHOLD).clamp(0., 1.);
        Some(SwipeIndicator { direction, progress })
    }

    /// Feeds one `ScrollEvent` into the gesture recognizer.
    ///
    /// Returns `Some(direction)` when a swipe finishes past [`THRESHOLD`].
    pub fn handle(
        &mut self,
        event: &ScrollEvent,
        now: Instant,
        enabled: bool,
        can_back: bool,
        can_forward: bool,
        horizontal_child: bool,
    ) -> Option<SwipeStep> {
        if !enabled || !event.delta.precise() {
            self.reset();
            return None;
        }
        let delta = event.delta.pixel_delta(px(1.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        match event.touch_phase {
            TouchPhase::Started => {
                self.armed = !horizontal_child;
                self.locked_horizontal = false;
                self.blocked = horizontal_child;
                self.dx = dx;
                self.dy = dy;
                self.last = Some(now);
                None
            }
            TouchPhase::Moved => {
                if !self.armed || self.blocked || horizontal_child {
                    self.blocked = true;
                    return None;
                }
                if self.last.is_some_and(|t| now.saturating_duration_since(t) > IDLE_RESET) {
                    self.reset();
                    return None;
                }
                self.last = Some(now);
                self.dx += dx;
                self.dy += dy;
                if !self.locked_horizontal {
                    let (ax, ay) = (self.dx.abs(), self.dy.abs());
                    if ay > 10. && ay >= ax {
                        // Clearly vertical: let normal scrolling run and ignore the rest of this gesture.
                        self.blocked = true;
                        return None;
                    }
                    if ax > 12. && ax > ay * 1.5 {
                        self.locked_horizontal = true;
                    }
                }
                if self.locked_horizontal {
                    let wants_back = self.dx > 0.;
                    if (wants_back && !can_back) || (!wants_back && !can_forward) {
                        self.dx = 0.;
                    }
                }
                None
            }
            TouchPhase::Cancelled => {
                self.reset();
                None
            }
            TouchPhase::Ended => {
                let committed = if self.armed && self.locked_horizontal && !self.blocked {
                    if self.dx >= THRESHOLD && can_back {
                        Some(SwipeStep::Back)
                    } else if self.dx <= -THRESHOLD && can_forward {
                        Some(SwipeStep::Forward)
                    } else {
                        None
                    }
                } else {
                    None
                };
                self.reset();
                committed
            }
        }
    }
}

/// Checks macOS System Settings -> Trackpad -> "Swipe between pages".
///
/// When disabled in macOS, that choice wins over Oxel's `tabs.swipe` setting.
#[cfg(target_os = "macos")]
pub fn system_swipe_enabled() -> bool {
    // AppKit `NSEvent.isSwipeTrackingFromScrollEventsEnabled` (class method returning BOOL).
    use objc2_app_kit::NSEvent;
    NSEvent::isSwipeTrackingFromScrollEventsEnabled()
}

#[cfg(not(target_os = "macos"))]
pub fn system_swipe_enabled() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use gpui_kit::{Modifiers, ScrollDelta, point};

    use super::*;

    fn ev(phase: TouchPhase, dx: f32, dy: f32) -> ScrollEvent {
        ScrollEvent {
            position: point(px(100.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            modifiers: Modifiers::none(),
            touch_phase: phase,
            ..Default::default()
        }
    }

    #[test]
    fn sideways_swipe_commits_only_past_threshold() {
        let now = Instant::now();
        let mut s = SwipeState::default();
        assert_eq!(s.handle(&ev(TouchPhase::Started, 2., 0.), now, true, true, false, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 40., 2.), now, true, true, false, false), None);
        assert!(s.indicator().is_some_and(|i| i.direction == SwipeStep::Back && i.progress < 1.));
        // Releasing early cancels.
        assert_eq!(s.handle(&ev(TouchPhase::Ended, 0., 0.), now, true, true, false, false), None);
        assert!(s.indicator().is_none());

        assert_eq!(s.handle(&ev(TouchPhase::Started, 0., 0.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 90., 4.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Ended, 0., 0.), now, true, true, true, false), Some(SwipeStep::Back));
        // Momentum after Ended is ignored.
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 120., 0.), now, true, true, true, false), None);
        assert!(s.indicator().is_none());
    }

    #[test]
    fn horizontal_scroll_child_and_vertical_moves_block_swipe() {
        let now = Instant::now();
        let mut s = SwipeState::default();
        assert_eq!(s.handle(&ev(TouchPhase::Started, 0., 0.), now, true, true, true, true), None);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 120., 0.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Ended, 0., 0.), now, true, true, true, false), None);

        assert_eq!(s.handle(&ev(TouchPhase::Started, 0., 0.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 2., 20.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 120., 0.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Ended, 0., 0.), now, true, true, true, false), None);
    }

    #[test]
    fn idle_gap_cancels_stale_gesture() {
        let now = Instant::now();
        let mut s = SwipeState::default();
        assert_eq!(s.handle(&ev(TouchPhase::Started, 0., 0.), now, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 100., 0.), now, true, true, true, false), None);
        let later = now + Duration::from_millis(500);
        assert_eq!(s.handle(&ev(TouchPhase::Moved, 10., 0.), later, true, true, true, false), None);
        assert_eq!(s.handle(&ev(TouchPhase::Ended, 0., 0.), later, true, true, true, false), None);
    }
}
