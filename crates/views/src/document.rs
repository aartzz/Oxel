//! A Markdown file as a page: GitHub's HTML in blocks, in a list that scrolls.

use std::{collections::HashSet, rc::Rc};

use gpui_kit::{prelude::*, *};
use render::{html::Block, links::FilePlace};
use ui::{Scrollbar, TextBetween, keep_selection};

pub(crate) use crate::content::{Draw, Fold, OnFold};
use crate::{
    content::{FindMark, OnJump, scan_block, text_between},
    find::{self, LeftOut},
};

pub struct Document {
    account: u64,
    html: String,
    place: Option<FilePlace>,
    blocks: Vec<Block>,
    list: ListState,
    folds: HashSet<Fold>,
    find_needle: String,
    find_hits: Vec<(usize, usize)>,
    find_current: usize,
    closed_folds: Vec<Fold>,
}

/// A part of it was opened or closed by hand, so a search has other matches.
pub struct Folded;

impl EventEmitter<Folded> for Document {}

impl Document {
    pub fn new(account: u64) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(600.));
        Self {
            account,
            html: String::new(),
            place: None,
            blocks: vec![],
            list,
            folds: HashSet::new(),
            find_needle: String::new(),
            find_hits: vec![],
            find_current: 0,
            closed_folds: vec![],
        }
    }

    /// `place` says which file it is, for links to other files.
    pub fn set_html(&mut self, html: &str, place: FilePlace, cx: &mut Context<Self>) {
        let place = Some(place);
        if self.html == html && self.place == place {
            return;
        }
        self.html = html.into();
        self.blocks = render::html::parse_at(html, place.as_ref());
        self.place = place;
        self.refresh(cx);
    }

    /// A repository file is source for a single drawing. Never parse its contents as HTML.
    pub(crate) fn set_drawing(&mut self, kind: &str, source: &str, cx: &mut Context<Self>) {
        self.html.clear();
        self.place = None;
        self.blocks = vec![Block::Embed { kind: kind.into(), source: source.into() }];
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        // Someone who writes looks at the same place again.
        let top = self.list.logical_scroll_top();
        self.list.reset(self.blocks.len());
        if top.item_ix < self.blocks.len() {
            self.list.scroll_to(top);
        }
        if !self.find_needle.is_empty() {
            let needle = self.find_needle.clone();
            self.look(&needle, cx);
        }
        cx.notify();
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Searches visible blocks for `needle` (lowercase), preserving the current match if still there.
    pub fn look(&mut self, needle: &str, cx: &mut Context<Self>) -> (usize, usize) {
        let prev = self.find_hits.get(self.find_current).copied();
        self.find_needle = needle.to_string();
        self.find_hits.clear();
        self.closed_folds.clear();
        if needle.is_empty() {
            self.find_current = 0;
            cx.notify();
            return (0, 0);
        }
        for (b, block) in self.blocks.iter().enumerate() {
            let scan = scan_block(1, b, block, &self.folds, needle);
            for occ in 0..scan.matches {
                self.find_hits.push((b, occ));
            }
            self.closed_folds.extend(scan.closed_folds);
        }
        self.find_current = find::keep_current(prev.as_ref(), &self.find_hits);
        cx.notify();
        (self.find_hits.len(), self.find_current)
    }

    pub fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        self.find_current = index;
        if let Some(&(block, _)) = self.find_hits.get(index) {
            self.list.scroll_to(ListOffset { item_ix: block, offset_in_item: px(0.) });
        }
        cx.notify();
    }

    pub fn clear_find(&mut self, cx: &mut Context<Self>) {
        if !self.find_needle.is_empty() || !self.find_hits.is_empty() {
            self.find_needle.clear();
            self.find_hits.clear();
            self.closed_folds.clear();
            self.find_current = 0;
            cx.notify();
        }
    }

    pub fn left_out(&self, unfold: Rc<dyn Fn(&mut App)>) -> Option<LeftOut> {
        let count = self.closed_folds.len();
        if count == 0 {
            return None;
        }
        let text = if count == 1 {
            "1 folded section isn't searched".into()
        } else {
            format!("{count} folded sections aren't searched").into()
        };
        Some(LeftOut { text, action: "Unfold".into(), open: Rc::new(move |_, cx| unfold(cx)) })
    }

    pub fn unfold_closed(&mut self, cx: &mut Context<Self>) {
        let folds = std::mem::take(&mut self.closed_folds);
        for fold in folds {
            if !self.folds.remove(&fold) {
                self.folds.insert(fold);
            }
        }
        self.list.remeasure();
        cx.notify();
    }

    fn row(&self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(block) = self.blocks.get(i) else { return div().into_any_element() };
        let weak = cx.weak_entity();
        let on_fold: OnFold = Rc::new(move |fold, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                this.list.remeasure();
                cx.emit(Folded);
                cx.notify();
            });
        });
        let width = (f32::from(window.viewport_size().width) - 80.).clamp(320., 948.);
        let view = cx.weak_entity();
        let on_jump: OnJump = Rc::new(move |place, cx| {
            let _ = view.update(cx, |this, cx| {
                let Some(block) = render::html::place_of(&this.blocks, place) else { return };
                let row = block;
                this.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
                cx.notify();
            });
        });
        let mark = (!self.find_needle.is_empty()).then(|| {
            let current = self.find_hits.get(self.find_current).filter(|(b, _)| *b == i).map(|(_, occ)| *occ);
            FindMark { needle: &self.find_needle, current }
        });
        let mut draw = Draw::new(self.account, 1, &self.folds, on_fold, width)
            .document()
            .jumps(on_jump)
            .find(mark)
            .at(i, i as u64);
        let column = div().w_full().max_w(px(1012.)).mx_auto().px(px(32.)).flex().flex_col();
        let block = draw.block(block, Some(window), cx);
        div()
            .id(("md-block", i))
            .w_full()
            .pt(px(if i == 0 { 24. } else { 0. }))
            .pb(px(16.))
            .child(column.child(block))
            .into_any_element()
    }
}

impl Render for Document {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.row(i, window, cx)));
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| {
            let this = view.read(cx);
            text_between(from, to, cx, |i| {
                let draw = Draw::new(this.account, 1, &this.folds, Rc::new(|_, _, _| {}), 0.).document();
                Some((draw.at(i as usize, i), this.blocks.get(i as usize)?))
            })
        });
        let name = format!("document {}", cx.entity_id());
        div()
            .relative()
            .size_full()
            .child(keep_selection(name, between, rows.size_full()))
            .child(Scrollbar::vertical(&self.list))
    }
}
