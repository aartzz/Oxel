//! Selectable text with mixed fonts, rounded inline code and clickable links.
//! gpui-kit's own SelectableText can't change font mid-line, so this uses the same public pieces.
use gpui_kit::base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};
use gpui_kit::*;
use std::ops::Range;

pub struct RichText { pub id: ElementId, pub order: u64, pub text: SharedString, pub styled: StyledText, pub code: Vec<Range<usize>>, pub links: Vec<(Range<usize>, String)> }

fn quads(layout: &TextLayout, r: &Range<usize>) -> Vec<Bounds<Pixels>> {
    let (Some(a), Some(b)) = (layout.position_for_index(r.start), layout.position_for_index(r.end)) else { return vec![] };
    let (full, h) = (layout.bounds(), layout.line_height());
    // GPUI puts the first index of a wrapped line at the end of the line before it.
    let a = match layout.position_for_index(r.start + 1) { Some(n) if n.y > a.y && r.start > 0 => point(full.left(), n.y), _ => a };
    if a.y == b.y { return vec![Bounds::from_corners(a, point(b.x, b.y + h))] }
    let mut v = vec![Bounds::from_corners(a, point(full.right(), a.y + h))];
    if b.y > a.y + h { v.push(Bounds::from_corners(point(full.left(), a.y + h), point(full.right(), b.y))) }
    v.push(Bounds::from_corners(point(full.left(), b.y), point(b.x, b.y + h)));
    v
}

impl Element for RichText {
    // A handle holds one run, so every block owns one. gpui-kit joins them across the window.
    type RequestLayoutState = TextSelectionHandle;
    type PrepaintState = Hitbox;
    fn id(&self) -> Option<ElementId> { Some(self.id.clone()) }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, g: Option<&GlobalElementId>, i: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, TextSelectionHandle) {
        let handle = window.with_element_state(g.unwrap(), |kept: Option<(TextSelectionHandle, Subscription)>, window| {
            let kept = kept.unwrap_or_else(|| { let h = TextSelectionHandle::new(self.text.clone(), cx); let s = h.refresh_window_on_change(window, cx); (h, s) });
            (kept.0.clone(), kept)
        });
        (self.styled.request_layout(g, i, window, cx).0, handle)
    }
    fn prepaint(&mut self, g: Option<&GlobalElementId>, i: Option<&InspectorElementId>, bounds: Bounds<Pixels>, handle: &mut TextSelectionHandle, window: &mut Window, cx: &mut App) -> Hitbox {
        self.styled.prepaint(g, i, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let reg = TextSelectionRegistration::new(hitbox.clone(), bounds).with_text_bounds(vec![bounds]).with_rendered_element(handle, window, cx).with_document_order(self.order);
        handle.register(reg, window, cx);
        hitbox
    }
    fn paint(&mut self, g: Option<&GlobalElementId>, i: Option<&InspectorElementId>, bounds: Bounds<Pixels>, handle: &mut TextSelectionHandle, hitbox: &mut Hitbox, window: &mut Window, cx: &mut App) {
        let layout = self.styled.layout().clone();
        for r in &self.code {
            for q in quads(&layout, r) {
                let q = Bounds::from_corners(point(q.left() - px(3.), q.top() + px(1.)), point(q.right() + px(3.), q.bottom() - px(1.)));
                window.paint_quad(fill(q, rgba(0x818b981f)).corner_radii(px(5.)));
            }
        }
        let run = TextSelectionRun::new(self.text.clone(), layout.clone(), bounds).with_document_order(self.order);
        let projection = handle.update_runs(&[run], cx);
        for r in projection.ranges().iter().flatten() { for q in quads(&layout, r) { window.paint_quad(fill(q, rgba(0x0969da33))) } }
        self.styled.paint(g, i, bounds, &mut (), &mut (), window, cx);
        if !self.links.is_empty() {
            let links = self.links.clone();
            if hitbox.is_hovered(window) && layout.index_for_position(window.mouse_position()).is_ok_and(|ix| links.iter().any(|l| l.0.contains(&ix))) { window.set_cursor_style(CursorStyle::PointingHand, hitbox) }
            let hitbox = hitbox.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, _| {
                if phase != DispatchPhase::Bubble || e.click_count != 1 || !hitbox.is_hovered(window) { return }
                if let Ok(ix) = layout.index_for_position(e.position) && let Some(l) = links.iter().find(|l| l.0.contains(&ix)) { println!("link clicked: {}", l.1) }
            });
        }
    }
}
