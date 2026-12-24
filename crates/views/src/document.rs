//! A Markdown file as a page: GitHub's HTML in blocks, in a list that scrolls.

use std::{collections::HashSet, rc::Rc};

use gpui_kit::{prelude::*, *};
use render::{html::Block, links::FilePlace};
use ui::{Scrollbar, TextBetween, keep_selection};

pub(crate) use crate::content::{Draw, Fold, OnFold};
use crate::content::{OnJump, text_between};

pub struct Document {
    account: u64,
    html: String,
    place: Option<FilePlace>,
    blocks: Vec<Block>,
    list: ListState,
    folds: HashSet<Fold>,
}

impl Document {
    pub fn new(account: u64) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(600.));
        Self { account, html: String::new(), place: None, blocks: vec![], list, folds: HashSet::new() }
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
        // Someone who writes looks at the same place again.
        let top = self.list.logical_scroll_top();
        self.list.reset(self.blocks.len());
        if top.item_ix < self.blocks.len() {
            self.list.scroll_to(top);
        }
        cx.notify();
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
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
        let mut draw =
            Draw::new(self.account, 1, &self.folds, on_fold, width).document().jumps(on_jump).at(i, i as u64);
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
