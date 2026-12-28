//! Keeps a selection whole while parts of it are scrolled out of view.
//!
//! gpui-kit forgets text that isn't drawn, and with it the selection that started there.
//! [`keep_selection`] goes around a scrolling list. It holds on to the two ends of the
//! selection and tells gpui-kit they are far above or below. The text in between comes from
//! the page, because a list only ever draws a part of it.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::{Rc, Weak},
};

use gpui_kit::{
    base::{TextSelectionCoverage, TextSelectionHandle, TextSelectionRegistration},
    *,
};

/// Everything strictly between two places in the reading order, block by block.
pub type TextBetween = Rc<dyn Fn(u64, u64, &mut App) -> Vec<SharedString>>;

/// Maps a selected byte range in the displayed text to the text that should be copied (e.g. restoring tabs).
pub type CopyRange = Rc<dyn Fn(Range<usize>) -> String>;

/// Far enough to be out of any window, near enough for exact positions.
const FAR: Pixels = px(100_000.);

thread_local! {
    /// The lists being drawn right now, innermost last.
    static DRAWING: RefCell<Vec<Rc<Kept>>> = const { RefCell::new(vec![]) };
}

/// What one list remembers between frames.
pub struct Kept {
    /// The places in the reading order drawn in this frame.
    drawn: RefCell<Vec<u64>>,
    /// Where the selection starts and ends, drawn or not.
    ends: RefCell<Vec<Rc<Selectable>>>,
    /// The block of the last click. A shift-click later selects from there.
    pressed: RefCell<Option<Rc<Selectable>>>,
    between: RefCell<TextBetween>,
}

/// One block of text that can be selected.
pub struct Selectable {
    pub handle: TextSelectionHandle,
    order: Cell<u64>,
    text: RefCell<SharedString>,
    copy_range: RefCell<Option<CopyRange>>,
    painted: RefCell<Option<Painted>>,
}

struct Painted {
    layout: TextLayout,
    range: Option<Range<usize>>,
    coverage: Option<TextSelectionCoverage>,
}

impl Kept {
    /// The blocks that must not be forgotten.
    fn blocks(&self) -> Vec<Rc<Selectable>> {
        let mut blocks = self.ends.borrow().clone();
        if let Some(pressed) = &*self.pressed.borrow()
            && !blocks.iter().any(|block| Rc::ptr_eq(block, pressed))
        {
            blocks.push(pressed.clone());
        }
        blocks
    }
}

impl Selectable {
    /// The block for `order`: the one that was scrolled out of view, or a new one.
    pub fn find_or_new(order: u64, text: &SharedString, copy_range: Option<CopyRange>, cx: &mut App) -> Rc<Self> {
        let kept = DRAWING.with_borrow(|drawing| drawing.last().cloned());
        if let Some(kept) = &kept
            && let Some(block) = kept.blocks().into_iter().find(|b| b.order.get() == order && *b.text.borrow() == *text)
        {
            *block.copy_range.borrow_mut() = copy_range;
            return block;
        }
        let has_copy = copy_range.is_some();
        let block = Rc::new(Self {
            handle: TextSelectionHandle::new(text.clone(), cx),
            order: Cell::new(order),
            text: RefCell::new(text.clone()),
            copy_range: RefCell::new(copy_range),
            painted: RefCell::new(None),
        });
        if let Some(kept) = kept {
            // The handle will own this, so it must not own the handle.
            let (this, kept) = (Rc::downgrade(&block), Rc::downgrade(&kept));
            block.handle.copy_with(move |cx| copy(&this, &kept, cx).unwrap_or_default(), cx);
        } else if has_copy {
            let this = Rc::downgrade(&block);
            block.handle.copy_with(move |cx| this.upgrade().map(|b| b.selected(cx)).unwrap_or_default(), cx);
        }
        block
    }

    /// Call while drawing the block, once it is registered.
    pub fn drawn(self: &Rc<Self>, order: u64, text: &SharedString, copy_range: Option<CopyRange>, cx: &App) {
        self.order.set(order);
        if *self.text.borrow() != *text {
            *self.text.borrow_mut() = text.clone();
        }
        *self.copy_range.borrow_mut() = copy_range;
        DRAWING.with_borrow(|drawing| {
            let Some(kept) = drawing.last() else { return };
            kept.drawn.borrow_mut().push(order);
            let mut ends = kept.ends.borrow_mut();
            ends.retain(|end| !Rc::ptr_eq(end, self));
            if self.is_end(cx) {
                ends.push(self.clone());
            }
        });
    }

    /// Call while painting, with the part of the text that is selected.
    pub fn painted(
        self: &Rc<Self>,
        layout: TextLayout,
        range: Option<Range<usize>>,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &App,
    ) {
        let coverage = self.handle.snapshot(cx).map(|s| s.coverage());
        *self.painted.borrow_mut() = Some(Painted { layout, range, coverage });
        let Some(kept) = DRAWING.with_borrow(|drawing| drawing.last().cloned()) else { return };
        let (this, hitbox) = (self.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
            let click = phase == DispatchPhase::Bubble && event.button == MouseButton::Left && !event.modifiers.shift;
            if click && hitbox.is_hovered(window) {
                *kept.pressed.borrow_mut() = Some(this.clone());
            }
        });
    }

    /// Whether the selection starts or ends in this block.
    fn is_end(&self, cx: &App) -> bool {
        let Some(snapshot) = self.handle.snapshot(cx) else { return false };
        let id = Some(self.handle.entity_id());
        snapshot.anchor().entity_id() == id || snapshot.cursor().entity_id() == id
    }

    /// The selected part of this block.
    fn selected(&self, cx: &App) -> String {
        let text = self.text.borrow();
        let painted = self.painted.borrow();
        let (Some(painted), Some(snapshot)) = (&*painted, self.handle.snapshot(cx)) else { return String::new() };
        let coverage = snapshot.coverage();
        let range = if coverage == TextSelectionCoverage::Full {
            0..text.len()
        } else if painted.coverage == Some(coverage) {
            painted.range.clone().unwrap_or(0..0)
        } else {
            // The other end moved while this one was out of view.
            let id = Some(self.handle.entity_id());
            let end = if snapshot.anchor().entity_id() == id { snapshot.anchor() } else { snapshot.cursor() };
            let at = painted.layout.bounds().origin + end.content_point();
            let index = painted.layout.index_for_position(at).unwrap_or_else(|nearest| nearest);
            match coverage {
                TextSelectionCoverage::FromStart => 0..index,
                _ => index..text.len(),
            }
        };
        if let Some(mapper) = &*self.copy_range.borrow() {
            return mapper(range);
        }
        text.get(range).unwrap_or_default().to_string()
    }
}

/// What a block adds to the copied text. The upper end of the selection speaks for all of
/// it, which also keeps empty lines: gpui-kit leaves them out.
fn copy(block: &Weak<Selectable>, kept: &Weak<Kept>, cx: &mut App) -> Option<String> {
    let (block, kept) = (block.upgrade()?, kept.upgrade()?);
    let ends = kept.ends.borrow().clone();
    let [a, b] = &ends[..] else { return Some(block.selected(cx)) };
    let (upper, lower) = if a.order.get() <= b.order.get() { (a, b) } else { (b, a) };
    if !Rc::ptr_eq(upper, &block) {
        return None;
    }
    let (from, to) = (upper.order.get(), lower.order.get());
    let between = kept.between.borrow().clone();
    let mut text = upper.selected(cx);
    for part in between(from, to, cx) {
        text.push('\n');
        text.push_str(&part);
    }
    Some(text + "\n" + &lower.selected(cx))
}

/// Goes around a scrolling list, see the top of this file. The name must tell documents apart, so
/// that a selection never carries over to another one.
pub fn keep_selection(name: impl Into<SharedString>, between: TextBetween, child: impl IntoElement) -> KeepSelection {
    KeepSelection { id: ElementId::Name(name.into()), between, child: child.into_any_element() }
}

pub struct KeepSelection {
    id: ElementId,
    between: TextBetween,
    child: AnyElement,
}

impl KeepSelection {
    /// Draws the child with `kept` in reach of the text inside.
    fn within<R>(&mut self, kept: &Rc<Kept>, draw: impl FnOnce(&mut AnyElement) -> R) -> R {
        struct Pop;
        impl Drop for Pop {
            fn drop(&mut self) {
                DRAWING.with_borrow_mut(|drawing| {
                    drawing.pop();
                });
            }
        }
        DRAWING.with_borrow_mut(|drawing| drawing.push(kept.clone()));
        let _guard = Pop;
        draw(&mut self.child)
    }
}

impl Element for KeepSelection {
    type RequestLayoutState = Rc<Kept>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Rc<Kept>) {
        let kept = window.with_element_state(id.expect("has an id"), |kept: Option<Rc<Kept>>, _| {
            let kept = kept.unwrap_or_else(|| {
                let between = RefCell::new(self.between.clone());
                Rc::new(Kept {
                    drawn: RefCell::default(),
                    ends: RefCell::default(),
                    pressed: RefCell::default(),
                    between,
                })
            });
            (kept.clone(), kept)
        });
        *kept.between.borrow_mut() = self.between.clone();
        kept.drawn.borrow_mut().clear();
        (self.within(&kept, |child| child.request_layout(window, cx)), kept)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        kept: &mut Rc<Kept>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(kept, |child| child.prepaint(window, cx));
        let first = kept.drawn.borrow().iter().min().copied();
        let mut away = kept.blocks();
        away.retain(|block| !kept.drawn.borrow().contains(&block.order.get()));
        for end in away {
            kept.ends.borrow_mut().retain(|e| !Rc::ptr_eq(e, &end));
            if end.is_end(cx) {
                kept.ends.borrow_mut().push(end.clone());
            } else if !kept.pressed.borrow().as_ref().is_some_and(|pressed| Rc::ptr_eq(pressed, &end)) {
                continue;
            }
            let above = first.is_none_or(|first| end.order.get() < first);
            let y = if above { bounds.top() - FAR } else { bounds.bottom() + FAR };
            let place = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.)));
            let hitbox = window.insert_hitbox(place, HitboxBehavior::Normal);
            let registration = TextSelectionRegistration::new(hitbox, place)
                .with_rendered_element(&end.handle, window, cx)
                .with_document_order(end.order.get());
            end.handle.register(registration, window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        kept: &mut Rc<Kept>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Before the text inside sees the click and names itself.
        let forget = kept.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left && !event.modifiers.shift {
                forget.pressed.take();
            }
        });
        self.within(kept, |child| child.paint(window, cx));
    }
}
