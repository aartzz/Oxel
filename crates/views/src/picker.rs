//! Reusable filterable picker popover for labels, assignees, reviewers, milestones, branches, and repos.

use std::ops::Range;

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Input, InputEvent, InputState, Octicon, Scrollbar, Spinner, color, octicon};

use crate::{
    avatar,
    bits::{hstack, vstack},
};

gpui_kit::actions!(picker, [Next, Previous, Dismiss]);

/// Bound after the pages' own keys, so that escape closes the picker first.
pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let field = Some("Picker > Input");
    vec![
        key("down", Next, field, "Next item", "Picker"),
        key("ctrl-n", Next, field, "Next item", "Picker"),
        key("up", Previous, field, "Previous item", "Picker"),
        key("ctrl-p", Previous, field, "Previous item", "Picker"),
        key("escape", Dismiss, field, "Dismiss menu", "Picker"),
    ]
}

const ROW_HEIGHT: f32 = 36.;

/// Leading visual on a picker row.
#[derive(Debug, Clone)]
pub enum PickerVisual {
    /// Six-digit RGB color (`0xRRGGBB`), drawn as a small circle.
    Color(u32),
    Avatar {
        account: u64,
        url: String,
    },
    Icon(Octicon),
}

/// One choice in a [`Picker`].
#[derive(Debug, Clone)]
pub struct PickerItem {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub visual: PickerVisual,
}

/// Optional action button pinned to the bottom of the picker.
#[derive(Debug, Clone)]
pub struct PickerFooter {
    pub label: SharedString,
    pub icon: Option<Octicon>,
}

/// Events emitted by [`Picker`].
#[derive(Debug, Clone)]
pub enum PickerEvent {
    /// Picker closed. Contains the final selected item IDs.
    Close(Vec<String>),
    /// The optional footer action was activated.
    Footer,
}

/// What was typed, from a picker whose items are looked up elsewhere.
pub struct Typed(pub String);

impl EventEmitter<PickerEvent> for Picker {}
impl EventEmitter<Typed> for Picker {}

pub struct Picker {
    title: SharedString,
    multi: bool,
    items: Vec<PickerItem>,
    filtered: Vec<usize>,
    selected: Vec<String>,
    cursor: usize,
    loading: bool,
    /// The text that the items answer, if they are looked up elsewhere.
    looked_up: Option<String>,
    labels: Option<(u64, String)>,
    footer: Option<PickerFooter>,
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl Picker {
    pub fn new(
        title: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        multi: bool,
        items: Vec<PickerItem>,
        selected: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder: SharedString = placeholder.into();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                let typed = this.input.read(cx).value().trim().to_string();
                if this.looked_up.as_ref().is_some_and(|answered| *answered != typed) {
                    this.cursor = 0;
                    this.loading = true;
                    cx.emit(Typed(typed));
                }
                this.refilter(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.activate_cursor(cx);
            }
            _ => {}
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));

        let filtered = (0..items.len()).collect();
        Self {
            title: title.into(),
            multi,
            items,
            filtered,
            selected,
            cursor: 0,
            loading: false,
            looked_up: None,
            labels: None,
            footer: None,
            input,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    pub fn for_labels(mut self, account: u64, repo: &str, cx: &mut Context<Self>) -> Self {
        let want = sync::labels::page(repo, None);
        let key = want.key();
        crate::hub(cx).read(cx).engine.want(account, want, sync::Priority::Now, 60);
        cx.subscribe(&crate::hub(cx).clone(), move |_, _, change: &store::Change, cx| {
            if matches!(change, store::Change::Page(a, k) if *a == account && *k == key) {
                cx.notify()
            }
        })
        .detach();
        self.labels = Some((account, repo.into()));
        self
    }

    fn label_actions(&self, cx: &mut Context<Self>) -> Option<Div> {
        use ui::ButtonVariants;
        let (account, repo) = self.labels.clone()?;
        let name = self.input.read(cx).value().trim().to_string();
        let hub = crate::hub(cx).clone();
        let saved = hub.read(cx).saved::<github::labels::LabelsAnswer>(account, &sync::labels::page(&repo, None));
        let write = saved.as_ref().and_then(|s| s.repository.as_ref()).is_some_and(|r| r.can_write());
        let state = hub.read(cx).engine.page_state(account, &sync::editing::labels(&repo).key());
        let create = write
            && !self.loading
            && !state.loading
            && state.error.is_none()
            && !name.is_empty()
            && name.chars().count() <= 50
            && !self.selected.iter().any(|id| sync::labels::same_name(id, &name))
            && !self.items.iter().any(|item| sync::labels::same_name(&item.title, &name));
        let at = repo.clone();
        Some(
            vstack(4.)
                .p(px(6.))
                .when(create, |d| {
                    d.child(ui::Button::new("make-label").ghost().label(format!("Create label \"{name}\"")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.labels.take().is_none() {
                                return;
                            }
                            let change = sync::labels::LabelChange::Create {
                                name: name.clone(),
                                color: crate::labels::random_color().into(),
                                description: String::new(),
                            };
                            if crate::hub(cx)
                                .read(cx)
                                .engine
                                .act(account, sync::Action::Label { repo: at.clone(), change })
                                .is_ok()
                            {
                                this.selected.push(name.clone());
                            }
                            this.close(cx);
                        }),
                    ))
                })
                .child(ui::Button::new("edit-labels").ghost().label("Edit labels").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.close(cx);
                        hub.update(cx, |hub, cx| {
                            hub.open(account, crate::Route::Labels { repo: repo.clone() }, false, cx)
                        });
                    },
                ))),
        )
    }

    pub fn with_footer(mut self, footer: Option<PickerFooter>) -> Self {
        self.footer = footer;
        self
    }

    pub fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Whoever opened this finds the items for what is typed, told by [`Typed`].
    pub fn looked_up(mut self) -> Self {
        self.looked_up = Some(String::new());
        self
    }

    /// Items that answer `typed`. Meanwhile something else may stand in the field.
    pub fn set_found(&mut self, items: Vec<PickerItem>, loading: bool, typed: String, cx: &mut Context<Self>) {
        let late = self.input.read(cx).value().trim() != typed;
        self.looked_up = Some(typed);
        self.set_items(items, loading || late, cx);
    }

    pub fn set_items(&mut self, items: Vec<PickerItem>, loading: bool, cx: &mut Context<Self>) {
        self.items = items;
        self.loading = loading;
        self.refilter(cx);
        cx.notify();
    }

    pub fn selected(&self) -> &[String] {
        &self.selected
    }

    fn refilter(&mut self, cx: &App) {
        let q = self.input.read(cx).value().to_lowercase();
        // Until the answer is there, those that fit already.
        let answered = self.looked_up.as_deref() == Some(self.input.read(cx).value().trim());
        let words: Vec<&str> = q.split_whitespace().collect();
        self.filtered = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if answered || words.is_empty() {
                    return true;
                }
                let title = item.title.to_lowercase();
                let detail = item.detail.as_deref().unwrap_or("").to_lowercase();
                words.iter().all(|w| title.contains(w) || detail.contains(w))
            })
            .map(|(i, _)| i)
            .collect();
        if self.cursor >= self.filtered.len() {
            self.cursor = 0;
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.filtered.is_empty() {
            return;
        }
        let max = self.filtered.len() - 1;
        self.cursor = self.cursor.saturating_add_signed(by).min(max);
        self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn toggle_item(&mut self, id: String, cx: &mut Context<Self>) {
        if self.multi {
            if let Some(pos) = self.selected.iter().position(|s| s == &id) {
                self.selected.remove(pos);
            } else {
                self.selected.push(id);
            }
            cx.notify();
        } else {
            self.selected = vec![id];
            cx.emit(PickerEvent::Close(self.selected.clone()));
        }
    }

    fn activate_cursor(&mut self, cx: &mut Context<Self>) {
        if let Some(&idx) = self.filtered.get(self.cursor)
            && let Some(item) = self.items.get(idx)
        {
            let id = item.id.clone();
            self.toggle_item(id, cx);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(PickerEvent::Close(self.selected.clone()));
    }

    fn row(&self, visible_ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(&idx) = self.filtered.get(visible_ix) else {
            return Empty.into_any_element();
        };
        let Some(item) = self.items.get(idx) else {
            return Empty.into_any_element();
        };
        let p = cx.palette();
        let checked = self.selected.iter().any(|s| s == &item.id);
        let active = self.cursor == visible_ix;
        let id = item.id.clone();
        let visual: AnyElement = match &item.visual {
            PickerVisual::Color(hex) => div()
                .size(px(12.))
                .flex_none()
                .rounded_full()
                .bg(rgb(*hex))
                .border_1()
                .border_color(color(p.border_muted))
                .into_any_element(),
            PickerVisual::Avatar { account, url } => avatar(*account, url, 20., cx),
            PickerVisual::Icon(icon) => octicon(*icon, p.fg_muted).into_any_element(),
        };

        let text = match &item.detail {
            Some(detail) if !detail.is_empty() => vstack(0.)
                .flex_1()
                .min_w_0()
                .child(div().truncate().line_height(px(20.)).child(item.title.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .line_height(px(14.))
                        .text_color(color(p.fg_muted))
                        .child(detail.clone()),
                )
                .into_any_element(),
            _ => div().flex_1().min_w_0().truncate().child(item.title.clone()).into_any_element(),
        };

        hstack(8.)
            .id(("picker-row", visible_ix))
            .role(Role::ListItem)
            .aria_label(item.title.clone())
            .aria_selected(checked)
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(10.))
            .cursor_pointer()
            .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cursor = visible_ix;
                this.toggle_item(id.clone(), cx);
            }))
            .child(
                div()
                    .w(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |d| d.child(octicon(Octicon::Check, p.fg_default).size(px(14.)))),
            )
            .child(visual)
            .child(text)
            .into_any_element()
    }
}

impl Focusable for Picker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let count = self.filtered.len();
        let list_h = (count as f32 * ROW_HEIGHT).clamp(ROW_HEIGHT, 260.);

        let body: AnyElement = if count == 0 {
            let msg: AnyElement = if self.loading {
                hstack(8.)
                    .justify_center()
                    .child(Spinner::new())
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Loading…"))
                    .into_any_element()
            } else {
                div()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child("Nothing found")
                    .when(!self.input.read(cx).value().is_empty(), |d| {
                        d.child(ui::Button::new("clear-picker-filter").small().label("Clear filter").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.input.update(cx, |input, cx| {
                                    input.set_value("", window, cx);
                                    input.focus(window, cx);
                                });
                            }),
                        ))
                    })
                    .into_any_element()
            };
            div().w_full().py(px(20.)).flex().items_center().justify_center().child(msg).into_any_element()
        } else {
            let rows = uniform_list(
                "picker-list",
                count,
                cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect::<Vec<_>>()),
            )
            .track_scroll(&self.scroll)
            .size_full();
            div()
                .relative()
                .w_full()
                .h(px(list_h))
                .child(rows)
                .child(Scrollbar::vertical(&self.scroll))
                .into_any_element()
        };

        let footer = self.footer.as_ref().map(|f| {
            hstack(6.)
                .id("picker-footer")
                .role(Role::Button)
                .aria_label(f.label.clone())
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)).text_color(color(p.fg_default)))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PickerEvent::Footer)))
                .children(f.icon.map(|icon| octicon(icon, p.fg_muted).size(px(14.))))
                .child(f.label.clone())
        });

        vstack(0.)
            .id("picker-popover")
            .occlude()
            .w(px(300.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .overflow_hidden()
            .key_context("Picker")
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Dismiss, _, cx| this.close(cx)))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(
                hstack(6.)
                    .px(px(12.))
                    .py(px(8.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(
                        div().flex_1().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(self.title.clone()),
                    )
                    .child(
                        div()
                            .id("picker-close")
                            .role(Role::Button)
                            .aria_label("Close")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                            .child(octicon(Octicon::X, p.fg_muted).size(px(12.))),
                    ),
            )
            .child(div().p(px(8.)).border_b_1().border_color(color(p.border_muted)).child(Input::new(&self.input)))
            .child(body)
            .children(footer)
            .children(self.label_actions(cx))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    struct TriggerHost {
        open: Option<Entity<Picker>>,
        second: bool,
        applied: Vec<String>,
    }

    impl TriggerHost {
        fn open_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let items = vec![
                PickerItem {
                    id: "a".into(),
                    title: "Alpha".into(),
                    detail: None,
                    visual: PickerVisual::Icon(Octicon::Tag),
                },
                PickerItem {
                    id: "b".into(),
                    title: "Beta".into(),
                    detail: None,
                    visual: PickerVisual::Icon(Octicon::Tag),
                },
            ];
            let picker = cx.new(|cx| Picker::new("Pick", "Filter", true, items, vec!["a".into()], window, cx));
            cx.subscribe(&picker, |this, _, event: &PickerEvent, cx| {
                this.open = None;
                if let PickerEvent::Close(chosen) = event {
                    this.applied = chosen.clone();
                }
                cx.notify();
            })
            .detach();
            self.open = Some(picker);
            self.second = false;
            cx.notify();
        }
    }

    impl Render for TriggerHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let is_open = self.open.is_some();
            div()
                .size_full()
                .child(
                    hstack(8.)
                        .child(ui::guard_menu_trigger(
                            ui::Button::new("t1").label("First").on_click(cx.listener(
                                |this, e: &ClickEvent, window, cx| {
                                    if !ui::take_closed_trigger(e, window, cx) {
                                        this.open_first(window, cx);
                                    }
                                },
                            )),
                            is_open,
                        ))
                        .child(ui::guard_menu_trigger(
                            ui::Button::new("t2").label("Second").on_click(cx.listener(
                                |this, e: &ClickEvent, window, cx| {
                                    if !ui::take_closed_trigger(e, window, cx) {
                                        this.second = true;
                                        cx.notify();
                                    }
                                },
                            )),
                            self.second,
                        )),
                )
                .children(self.open.clone().map(|p| deferred(div().absolute().top(px(40.)).left_0().child(p))))
        }
    }

    #[gpui_kit::test]
    fn second_click_on_picker_trigger_closes_and_applies_choices(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        });
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let (_, vcx) = cx.add_window_view(move |window, cx| {
            let host = cx.new(|_| TriggerHost { open: None, second: false, applied: vec![] });
            *slot_in.borrow_mut() = Some(host.clone());
            gpui_kit::component::Root::new(host, window, cx)
        });
        let host = slot.borrow().clone().unwrap();
        vcx.simulate_resize(size(px(500.), px(400.)));
        vcx.run_until_parked();
        let t1 = point(px(28.), px(16.));
        // First click opens.
        vcx.simulate_click(t1, Modifiers::default());
        vcx.run_until_parked();
        assert!(vcx.read(|cx| host.read(cx).open.is_some()), "first click should open picker");
        // Second click closes instead of reopening, and applies selection.
        vcx.simulate_click(t1, Modifiers::default());
        vcx.run_until_parked();
        assert!(vcx.read(|cx| host.read(cx).open.is_none()), "second click should close picker");
        assert_eq!(vcx.read(|cx| host.read(cx).applied.clone()), vec!["a"]);
        // Third click opens again.
        vcx.simulate_click(t1, Modifiers::default());
        vcx.run_until_parked();
        assert!(vcx.read(|cx| host.read(cx).open.is_some()), "third click should reopen picker");
        // Clicking second trigger closes the first and opens the second in one click.
        vcx.simulate_click(point(px(90.), px(16.)), Modifiers::default());
        vcx.run_until_parked();
        assert!(vcx.read(|cx| host.read(cx).open.is_none()), "clicking second trigger closes first");
        assert!(vcx.read(|cx| host.read(cx).second), "clicking second trigger opens second in one click");
    }
}
