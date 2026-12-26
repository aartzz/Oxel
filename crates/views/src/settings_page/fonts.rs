//! Searchable font menu for Interface font and Code font.
//!
//! Uses `uniform_list` so each family is only drawn in its own font while its row is on screen.

use std::sync::Arc;

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Input, InputEvent, InputState, Octicon, Scrollbar, Switch, color, fonts, octicon};

use crate::bits::hstack;

gpui_kit::actions!(font_menu, [Next, Previous, Dismiss]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let field = Some("FontMenu > Input");
    let menu = Some("FontMenu");
    vec![
        key("down", Next, field, "Next font", "Fonts"),
        key("ctrl-n", Next, field, "Next font", "Fonts"),
        key("up", Previous, field, "Previous font", "Fonts"),
        key("ctrl-p", Previous, field, "Previous font", "Fonts"),
        key("escape", Dismiss, field, "Dismiss menu", "Fonts"),
        key("escape", Dismiss, menu, "Dismiss menu", "Fonts"),
    ]
}

const WIDTH: f32 = 300.;
const HEIGHT: f32 = 380.;
const ROW_HEIGHT: f32 = 32.;

/// One row in the menu: either the built-in default or an installed family.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    Default,
    Family(SharedString),
}

pub enum FontEvent {
    /// Under the pointer or arrow keys now. `None` means the built-in default.
    Pointed(Option<SharedString>),
    /// Picked by click or Enter. `None` means the built-in default.
    Chosen(Option<SharedString>),
    Closed,
}

pub struct FontMenu {
    code: bool,
    chosen: Option<SharedString>,
    all: Option<Arc<Vec<fonts::FontFamily>>>,
    show_all: bool,
    rows: Vec<Row>,
    at: usize,
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<FontEvent> for FontMenu {}

impl Focusable for FontMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FontMenu {
    pub fn new(code: bool, chosen: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search fonts…"));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                this.refilter(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.choose_current(cx),
            _ => {}
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));

        let all = fonts::catalog(cx);
        let chosen = chosen.filter(|s| !s.is_empty()).map(SharedString::from);
        // If the chosen code font is proportional, start with "Show all" on so it is visible.
        let show_all = code
            && chosen.as_ref().is_some_and(|name| {
                all.as_ref().is_some_and(|list| list.iter().any(|f| f.name == *name && !f.fixed_width))
            });
        let mut this = Self {
            code,
            chosen,
            all,
            show_all,
            rows: vec![],
            at: 0,
            input,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.rebuild_rows("");
        this.select_chosen();
        if this.all.is_none() {
            let weak = cx.weak_entity();
            fonts::load(cx, move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.all = fonts::catalog(cx);
                    if this.code
                        && let Some(chosen) = &this.chosen
                        && this
                            .all
                            .as_ref()
                            .is_some_and(|list| list.iter().any(|f| f.name == *chosen && !f.fixed_width))
                    {
                        this.show_all = true;
                    }
                    let query = this.input.read(cx).value().to_string();
                    this.rebuild_rows(&query);
                    this.select_chosen();
                    cx.notify();
                });
            });
        }
        this
    }

    fn default_label(&self) -> &'static str {
        if self.code { fonts::default_code_label() } else { fonts::default_ui_label() }
    }

    fn default_family(&self) -> SharedString {
        let look = ui::Look::default();
        if self.code { look.code_font } else { look.ui_font }
    }

    fn rebuild_rows(&mut self, query: &str) {
        let q = query.trim().to_lowercase();
        let mut rows = Vec::new();
        let def_label = self.default_label().to_lowercase();
        if q.is_empty() || "default".contains(&q) || def_label.contains(&q) {
            rows.push(Row::Default);
        }
        if let Some(all) = &self.all {
            let matches = |f: &&fonts::FontFamily| q.is_empty() || f.name.to_lowercase().contains(&q);
            if self.code {
                // Fixed-width families always come first in the code menu.
                rows.extend(all.iter().filter(|f| f.fixed_width && matches(f)).map(|f| Row::Family(f.name.clone())));
                if self.show_all {
                    rows.extend(
                        all.iter().filter(|f| !f.fixed_width && matches(f)).map(|f| Row::Family(f.name.clone())),
                    );
                }
            } else {
                rows.extend(all.iter().filter(matches).map(|f| Row::Family(f.name.clone())));
            }
        }
        self.rows = rows;
        self.at = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn select_chosen(&mut self) {
        let target = match &self.chosen {
            None => Row::Default,
            Some(name) => Row::Family(name.clone()),
        };
        if let Some(ix) = self.rows.iter().position(|r| *r == target) {
            self.at = ix;
            self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        self.rebuild_rows(&query);
        if let Some(row) = self.rows.get(self.at) {
            cx.emit(FontEvent::Pointed(row_value(row)));
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let next = self.at.saturating_add_signed(by).min(self.rows.len() - 1);
        self.point(next, cx);
        self.scroll.scroll_to_item(self.at, ScrollStrategy::Nearest);
    }

    fn point(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.at != index
            && let Some(row) = self.rows.get(index)
        {
            self.at = index;
            cx.emit(FontEvent::Pointed(row_value(row)));
            cx.notify();
        }
    }

    fn choose_current(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(self.at) {
            cx.emit(FontEvent::Chosen(row_value(row)));
        }
    }

    pub fn set_show_all(&mut self, show_all: bool, cx: &mut Context<Self>) {
        if self.show_all != show_all {
            self.show_all = show_all;
            let query = self.input.read(cx).value().to_string();
            self.rebuild_rows(&query);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn visible_names(&self) -> Vec<Option<String>> {
        self.rows
            .iter()
            .map(|r| match r {
                Row::Default => None,
                Row::Family(name) => Some(name.to_string()),
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
        self.refilter(cx);
        cx.notify();
    }
}

fn row_value(row: &Row) -> Option<SharedString> {
    match row {
        Row::Default => None,
        Row::Family(name) => Some(name.clone()),
    }
}

impl Render for FontMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let count = self.rows.len();
        let list = if self.all.is_none() && count <= 1 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(p.fg_muted))
                .child("Loading installed fonts…")
                .into_any_element()
        } else if count == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(p.fg_muted))
                .child("No matching fonts")
                .into_any_element()
        } else {
            let uniform = uniform_list(
                "font-menu-list",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let p = cx.palette();
                    let default_label = this.default_label();
                    let default_family = this.default_family();
                    range
                        .filter_map(|index| {
                            let row = this.rows.get(index)?;
                            let active = index == this.at;
                            let (selected, label, detail, family, value) = match row {
                                Row::Default => (
                                    this.chosen.is_none(),
                                    SharedString::from("Default"),
                                    Some(SharedString::from(default_label)),
                                    default_family.clone(),
                                    None,
                                ),
                                Row::Family(name) => (
                                    this.chosen.as_ref() == Some(name),
                                    name.clone(),
                                    None,
                                    name.clone(),
                                    Some(name.clone()),
                                ),
                            };
                            let aria = match &detail {
                                Some(d) => format!("Default ({d})"),
                                None => label.to_string(),
                            };
                            Some(
                                hstack(8.)
                                    .id(("font-row", index))
                                    .role(Role::ListItem)
                                    .aria_label(aria)
                                    .aria_selected(selected)
                                    .w_full()
                                    .h(px(ROW_HEIGHT))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .when(active, |d| d.bg(color(p.control_transparent_bg_hover)))
                                    .on_mouse_move(cx.listener(move |this, _, _, cx| this.point(index, cx)))
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(FontEvent::Chosen(value.clone()))))
                                    .child(div().flex_1().min_w_0().truncate().font_family(family).child(label))
                                    .children(detail.map(|d| {
                                        div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(d)
                                    }))
                                    .when(selected, |d| d.child(octicon(Octicon::Check, p.fg_default))),
                            )
                        })
                        .collect()
                }),
            )
            .size_full()
            .px(px(8.))
            .py(px(4.))
            .track_scroll(&self.scroll);
            div()
                .id("font-menu-list-box")
                .role(Role::List)
                .relative()
                .flex_1()
                .min_h_0()
                .child(uniform)
                .child(Scrollbar::vertical(&self.scroll))
                .into_any_element()
        };

        let header = div()
            .p(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(Input::new(&self.input).aria_label("Search fonts"));

        let footer = self.code.then(|| {
            hstack(8.)
                .justify_between()
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child("Show all")
                .child(
                    Switch::new("show-all-fonts")
                        .accessibility_label("Show all fonts")
                        .checked(self.show_all)
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.set_show_all(*on, cx))),
                )
        });

        div()
            .id("font-menu")
            .occlude()
            .key_context("FontMenu")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(FontEvent::Closed)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(FontEvent::Closed)))
            .flex()
            .flex_col()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .rounded(px(12.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .overflow_hidden()
            .text_size(px(14.))
            .child(header)
            .child(list)
            .children(footer)
    }
}
