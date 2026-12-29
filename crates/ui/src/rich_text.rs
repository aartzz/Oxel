//! Selectable text with mixed fonts, rounded inline code and clickable links.
//!
//! gpui-kit's own `SelectableText` can't change font inside a line, so this uses the same
//! public pieces.

use std::{cell::Cell, ops::Range, rc::Rc};

use gpui_kit::{
    base::{TextSelectionRegistration, TextSelectionRun},
    *,
};

use crate::{
    keep_selection::{CopyRange, Selectable},
    theme::{ActiveLook, color},
};

/// Called with the link and whether Cmd was held.
pub type OnLink = Rc<dyn Fn(&str, bool, &mut Window, &mut App)>;

pub struct RichText {
    pub id: ElementId,
    /// Place in the reading order, so text copied across blocks comes out in order.
    pub order: u64,
    pub text: SharedString,
    pub styled: StyledText,
    /// Drawn on a rounded grey background.
    pub code: Vec<Range<usize>>,
    pub links: Rc<[(Range<usize>, SharedString)]>,
    pub on_link: OnLink,
    /// Optional mapper from a displayed byte range to copied text (e.g. restoring tabs).
    pub copy: Option<CopyRange>,
}

pub fn noop_link() -> OnLink {
    Rc::new(|_, _, _, _| {})
}

impl RichText {
    /// Plain selectable text matching the surrounding font and color.
    pub fn plain(id: impl Into<ElementId>, order: u64, text: impl Into<SharedString>) -> Self {
        let text: SharedString = text.into();
        let styled = StyledText::new(text.clone());
        Self { id: id.into(), order, text, styled, code: vec![], links: Rc::from([]), on_link: noop_link(), copy: None }
    }

    /// Pre-styled selectable text with matching plain copy text.
    pub fn styled(id: impl Into<ElementId>, order: u64, text: impl Into<SharedString>, styled: StyledText) -> Self {
        Self {
            id: id.into(),
            order,
            text: text.into(),
            styled,
            code: vec![],
            links: Rc::from([]),
            on_link: noop_link(),
            copy: None,
        }
    }

    pub fn with_code(mut self, code: Vec<Range<usize>>) -> Self {
        self.code = code;
        self
    }

    pub fn with_links(mut self, links: Rc<[(Range<usize>, SharedString)]>, on_link: OnLink) -> Self {
        self.links = links;
        self.on_link = on_link;
        self
    }
}

/// The rectangles a range of text covers, one per line.
fn quads(layout: &TextLayout, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
    let (Some(a), Some(b)) = (layout.position_for_index(range.start), layout.position_for_index(range.end)) else {
        return vec![];
    };
    let (full, height) = (layout.bounds(), layout.line_height());
    // GPUI puts the first index of a wrapped line at the end of the line before it.
    let a = match layout.position_for_index(range.start + 1) {
        Some(next) if next.y > a.y && range.start > 0 => point(full.left(), next.y),
        _ => a,
    };
    if a.y == b.y {
        return vec![Bounds::from_corners(a, point(b.x, b.y + height))];
    }
    let mut quads = vec![Bounds::from_corners(a, point(full.right(), a.y + height))];
    if b.y > a.y + height {
        quads.push(Bounds::from_corners(point(full.left(), a.y + height), point(full.right(), b.y)));
    }
    quads.push(Bounds::from_corners(point(full.left(), b.y), point(b.x, b.y + height)));
    quads
}

type PressState = Rc<Cell<Option<(Point<Pixels>, MouseButton)>>>;
type KeptRichState = (Rc<Selectable>, Subscription, PressState);

impl Element for RichText {
    // A handle holds one run, so every block owns one. gpui-kit joins them across the window.
    type RequestLayoutState = (Rc<Selectable>, PressState);
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let global = id.expect("rich text always has an id");
        let state = window.with_element_state(global, |kept: Option<KeptRichState>, window| {
            let kept = kept.unwrap_or_else(|| {
                let block = Selectable::find_or_new(self.order, &self.text, self.copy.clone(), cx);
                let redraw = block.handle.refresh_window_on_change(window, cx);
                (block, redraw, Rc::new(Cell::new(None)))
            });
            ((kept.0.clone(), kept.2.clone()), kept)
        });
        (self.styled.request_layout(id, inspector, window, cx).0, state)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (block, _): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.styled.prepaint(id, inspector, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&block.handle, window, cx)
            .with_document_order(self.order);
        block.handle.register(registration, window, cx);
        block.drawn(self.order, &self.text, self.copy.clone(), cx);
        hitbox
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (block, pressed): &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let p = cx.palette();
        let layout = self.styled.layout().clone();
        for range in &self.code {
            for q in quads(&layout, range) {
                let q = Bounds::from_corners(
                    point(q.left() - px(3.), q.top() + px(1.)),
                    point(q.right() + px(3.), q.bottom() - px(1.)),
                );
                window.paint_quad(fill(q, color(p.bg_neutral_muted)).corner_radii(px(5.)));
            }
        }
        let run = TextSelectionRun::new(self.text.clone(), layout.clone(), bounds).with_document_order(self.order);
        let selected = block.handle.update_runs(&[run], cx);
        block.painted(layout.clone(), selected.ranges().first().cloned().flatten(), hitbox, window, cx);
        for range in selected.ranges().iter().flatten() {
            for q in quads(&layout, range) {
                window.paint_quad(fill(q, color(p.selection_bg)));
            }
        }
        self.styled.paint(id, inspector, bounds, &mut (), &mut (), window, cx);
        // Everywhere a press starts a selection. The hand over a link comes later, and the last one wins.
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        let down_slot = pressed.clone();
        let down_hitbox = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble
                && matches!(event.button, MouseButton::Left | MouseButton::Middle)
                && down_hitbox.is_hovered(window)
            {
                // Do not stop propagation so gpui-base's TextSelection starts tracking drags.
                down_slot.set(Some((event.position, event.button)));
            }
        });
        if self.links.is_empty() {
            let up_slot = pressed.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && let Some((start, button)) = up_slot.take()
                    && button == event.button
                {
                    let dx = f32::from(event.position.x - start.x);
                    let dy = f32::from(event.position.y - start.y);
                    let dragged = (dx * dx + dy * dy).sqrt() > 3.0;
                    if dragged || !base::TextSelection::selected_text(window, cx).is_empty() {
                        // Prevent enclosing clickable list rows from opening after dragging over selectable text.
                        cx.stop_propagation();
                    }
                }
            });
            return;
        }
        let links = self.links.clone();
        let link_at = move |position: Point<Pixels>| {
            let index = layout.index_for_position(position).ok()?;
            links.iter().find(|(range, _)| range.contains(&index)).map(|(_, url)| url.clone())
        };
        let hand = hitbox.is_hovered(window) && link_at(window.mouse_position()).is_some();
        if hand {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        // Moving inside the text draws nothing anew, so ask for it at the edge of a link. A hitbox for every link
        // would do too, but in code every name is one.
        let (view, area, on_a_link) = (window.current_view(), hitbox.clone(), link_at.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && area.is_hovered(window) && on_a_link(event.position).is_some() != hand
            {
                cx.notify(view);
            }
        });
        let (hitbox, on_link, up_slot) = (hitbox.clone(), self.on_link.clone(), pressed.clone());
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && let Some((start, button)) = up_slot.take()
                && button == event.button
            {
                let dx = f32::from(event.position.x - start.x);
                let dy = f32::from(event.position.y - start.y);
                let dragged = (dx * dx + dy * dy).sqrt() > 3.0;
                if dragged {
                    cx.stop_propagation();
                    return;
                }
                if event.click_count == 1
                    && hitbox.is_hovered(window)
                    && let Some(url) = link_at(event.position)
                {
                    if event.button == MouseButton::Middle {
                        cx.stop_propagation();
                        on_link(&url, true, window, cx);
                    } else if event.button == MouseButton::Left
                        && base::TextSelection::selected_text(window, cx).is_empty()
                    {
                        cx.stop_propagation();
                        on_link(&url, event.modifiers.secondary(cx), window, cx);
                    }
                }
            }
        });
    }
}

/// Goes last into something clickable (and `relative`) with `RichText` in it, where the hand must win over the text cursor.
pub fn hand_over_text() -> Div {
    div().absolute().inset_0().cursor_pointer()
}

/// Called while the pointer moves over a link, with the link and the visible box of its line under the pointer.
pub type OnPoint = Rc<dyn Fn(&str, Bounds<Pixels>, &MouseMoveEvent, &mut Window, &mut App)>;

/// Text that also says when the pointer is on one of its links.
pub struct Pointing {
    pub text: RichText,
    pub on_point: OnPoint,
}

impl Element for Pointing {
    type RequestLayoutState = <RichText as Element>::RequestLayoutState;
    type PrepaintState = <RichText as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.text.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.text.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        block: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.text.prepaint(id, inspector, bounds, block, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        block: &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.paint(id, inspector, bounds, block, hitbox, window, cx);
        if self.text.links.is_empty() {
            return;
        }
        let (links, layout) = (self.text.links.clone(), self.text.styled.layout().clone());
        let (hitbox, on_point) = (hitbox.clone(), self.on_point.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            let Ok(index) = layout.index_for_position(event.position) else { return };
            let Some((range, url)) = links.iter().find(|(range, _)| range.contains(&index)) else { return };
            let lines = quads(&layout, range);
            // Only the line under the pointer: a box around all of them has other text in it.
            if let Some(line) = lines.into_iter().find(|line| line.contains(&event.position)) {
                on_point(url, line.intersect(&hitbox.content_mask.bounds), event, window, cx);
            }
        });
    }
}
