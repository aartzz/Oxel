//! Changing many issues and pull requests at once.

#[cfg(test)]
mod checks;
mod choice;
mod header;
pub mod plan;
mod progress;
mod question;

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, bulk::Bulk, wants};
use ui::{ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Octicon, color, octicon};

use crate::{
    bits::{hstack, vstack},
    hub,
    picker::Picker,
};
use choice::Choice;
use header::Field;
use plan::{Plan, Target, Wish};

gpui_kit::actions!(many, [Toggle, RangeTo, AllRows, ClearRows, Confirm]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Search && !Input");
    vec![
        key("x", Toggle, nav, "Select row", "Selection"),
        key("shift-x", RangeTo, nav, "Select range", "Selection"),
        key("cmd-a", AllRows, nav, "Select all rows", "Selection"),
        key("escape", ClearRows, Some("Choosing && !Input"), "Clear selection", "Selection"),
        key("enter", Confirm, Some("Confirming"), "Confirm", "Selection"),
    ]
}

pub(crate) struct Many {
    account: u64,
    focus: FocusHandle,
    choice: Choice,
    wish: Option<Wish>,
    /// While it has the keyboard, Enter confirms.
    asking: FocusHandle,
    /// The question on screen: its words, and which changes they stand for.
    asked: Option<Asked>,
    picker: Option<(Field, String, Entity<Picker>)>,
    bulks: Vec<Bulk>,
    search: bool,
    error: Option<String>,
}

type Asked = (String, Vec<(String, u64)>);

pub(crate) struct Finished;
impl EventEmitter<Finished> for Many {}

impl Many {
    pub fn new(account: u64, focus: FocusHandle, search: bool, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            account,
            focus,
            search,
            choice: Choice::default(),
            wish: None,
            asking: cx.focus_handle(),
            asked: None,
            picker: None,
            bulks: vec![],
            error: None,
        };
        cx.subscribe(&hub(cx).clone(), |this, _, event: &Change, cx| match event {
            Change::Outbox(a) if *a == this.account => this.progress(cx),
            Change::Inbox(a) if *a == this.account && matches!(this.wish, Some(Wish::Read)) => cx.notify(),
            Change::Page(a, key) if *a == this.account && this.any() => {
                if let Some((field, repo, picker)) = &this.picker
                    && field.want(repo).key() == *key
                {
                    let items = this.options(*field, repo, cx);
                    picker.update(cx, |p, cx| p.set_items(items, false, cx));
                }
                if this.wish.is_some() {
                    cx.notify();
                }
            }
            _ => {}
        })
        .detach();
        this.progress(cx);
        this
    }

    pub fn set_rows(&mut self, rows: Vec<Target>) {
        self.choice.set_rows(rows);
        if !self.any() {
            self.wish = None;
            self.picker = None;
            self.error = None;
        }
    }

    pub fn clear(&mut self) {
        self.choice.clear();
        self.wish = None;
        self.picker = None;
        self.error = None;
    }

    pub fn any(&self) -> bool {
        self.choice.len() > 0
    }

    pub fn asking(&self) -> bool {
        self.wish.is_some()
    }

    pub fn chosen(&self, index: usize) -> bool {
        self.choice.has(index)
    }

    fn select(&mut self, index: Option<usize>, shift: bool, cx: &mut Context<Self>) {
        if self.asking() {
            return;
        }
        if let Some(i) = index {
            self.choice.toggle(i, shift)
        } else {
            self.choice.all()
        }
        self.picker = None;
        for repo in self.choice.targets().into_iter().map(|t| t.repo).collect::<std::collections::HashSet<_>>() {
            hub(cx).read(cx).engine.want(self.account, wants::repository(&repo), Priority::Now, 600);
        }
        cx.notify();
    }

    fn ask(&mut self, wish: Wish, window: &mut Window, cx: &mut Context<Self>) {
        self.wish = Some(wish);
        self.asked = None;
        self.asking.focus(window, cx);
        cx.notify();
    }
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wish.take().is_none() {
            self.clear();
        }
        self.error = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn keys(view: &Entity<Self>, root: Stateful<Div>, at: Option<usize>, cx: &App) -> Stateful<Div> {
        let context = if view.read(cx).any() { "Search Filterable Choosing" } else { "Search Filterable" };
        let (one, range, all, clear) = (view.clone(), view.clone(), view.clone(), view.clone());
        root.key_context(context)
            .on_action(move |_: &Toggle, _, cx| {
                if let Some(i) = at {
                    one.update(cx, |m, cx| m.select(Some(i), false, cx))
                }
            })
            .on_action(move |_: &RangeTo, _, cx| {
                if let Some(i) = at {
                    range.update(cx, |m, cx| m.select(Some(i), true, cx))
                }
            })
            .on_action(move |_: &AllRows, _, cx| all.update(cx, |m, cx| m.select(None, false, cx)))
            .on_action(move |_: &ClearRows, window, cx| clear.update(cx, |m, cx| m.cancel(window, cx)))
    }

    pub fn checkbox(view: &Entity<Self>, index: Option<usize>, title: &str, selected: bool, cx: &App) -> Div {
        view.read(cx).tick(view, index, title, selected)
    }

    fn tick(&self, view: &Entity<Self>, index: Option<usize>, title: &str, selected: bool) -> Div {
        let full = self.choice.full();
        let name = index
            .map_or_else(|| "Select all".to_string(), |i| format!("Select #{} {title}", self.choice.rows[i].number));
        let view = view.clone();
        let tick = div();
        #[cfg(test)]
        let tick = tick.debug_selector(move || format!("choose-{index:?}"));
        tick.flex_none()
            .size(px(16.))
            .when(index.is_some() && !selected && !self.any(), |d| {
                d.invisible().group_hover("many-row", |s| s.visible())
            })
            .child(
                Checkbox::new(("choose", index.unwrap_or(usize::MAX)))
                    .accessibility_label(name)
                    .checked(index.map_or(full, |i| self.chosen(i)))
                    .indeterminate(index.is_none() && self.any() && !full)
                    .on_change(move |_, window, cx| {
                        cx.stop_propagation();
                        view.update(cx, |m, cx| {
                            m.focus.focus(window, cx);
                            m.select(index, window.modifiers().shift, cx);
                        })
                    }),
            )
    }
}

#[cfg(test)]
impl Many {
    pub(crate) fn ask_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(Wish::Close("completed"), window, cx);
    }
}
