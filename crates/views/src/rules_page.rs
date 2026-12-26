//! Local inbox rules and their effect on cached notifications.
mod form;
pub use form::RuleForm;
pub(crate) use form::keys;

use crate::{
    Page, Route, SettingsChanged,
    bits::{heading, hstack, icon_button, page_column, strong, vstack},
    hub, rules,
};
use gpui_kit::{prelude::*, *};
use settings::{Rule, SettingsError, SettingsFile};
use store::{Change, Thread};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, Switch, WindowExt, color, octicon, time,
};

pub(crate) fn open(route: Route, cx: &mut App) {
    hub(cx).clone().update(cx, |h, cx| h.open(0, route, false, cx));
}

fn save(change: impl FnOnce(&SettingsFile) -> Result<(), SettingsError>, cx: &mut App) -> Result<(), SettingsError> {
    hub(cx).clone().update(cx, |h, cx| h.try_change_settings(change, cx))
}

fn watch<T: 'static>(cx: &mut Context<T>, reload: fn(&mut T, &App)) {
    let hub = hub(cx).clone();
    cx.subscribe(&hub, |_, _, _: &SettingsChanged, cx| cx.notify()).detach();
    cx.subscribe(&hub, move |this, _, change: &Change, cx| {
        if matches!(change, Change::Inbox(_) | Change::Items(_) | Change::Accounts) {
            reload(this, cx);
            cx.notify();
        }
    })
    .detach();
}

fn frame(focus: &FocusHandle, window: &Window, cx: &App, body: Div) -> Stateful<Div> {
    div()
        .id("rules-page")
        .track_focus(focus)
        .size_full()
        .overflow_y_scroll()
        .bg(color(cx.palette().bg_default))
        .child(page_column(window).py(px(16.)).child(body))
}

#[derive(Clone)]
struct Dragged(usize, Rule);
impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div().p(px(8.)).bg(color(p.bg_default)).text_color(color(p.fg_default)).child(rules::condition(&self.1))
    }
}

pub struct RulesPage {
    focus: FocusHandle,
    threads: Vec<Thread>,
    error: Option<String>,
    target: Option<(usize, bool)>,
}

impl RulesPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        watch(cx, Self::reload);
        let mut page = Self { focus: cx.focus_handle(), threads: vec![], error: None, target: None };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &App) {
        let h = hub(cx).read(cx);
        self.threads = h.store.inbox(h.scope).unwrap_or_default();
    }

    fn change(&mut self, edit: impl FnOnce(&SettingsFile) -> Result<(), SettingsError>, cx: &mut Context<Self>) {
        self.error = save(edit, cx).err().map(|e| e.to_string());
        cx.notify();
    }

    fn menu(i: usize, rule: Rule, n: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        Button::new(("more", i)).ghost().icon(Octicon::KebabHorizontal).tooltip("More").dropdown_menu(
            move |mut menu, _, _| {
                for (label, before) in [("Move up", i.checked_sub(1)), ("Move down", (i + 1 < n).then_some(i + 2))] {
                    let Some(at) = before else { continue };
                    let (view, r) = (view.clone(), rule.clone());
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let _ =
                            view.update(cx, |this, cx| this.change(|f| f.move_rule(i, &r, (at < n).then_some(at)), cx));
                    }));
                }
                let (view, r) = (view.clone(), rule.clone());
                menu.item(PopupMenuItem::new("Remove…").on_click(move |_, window, cx| {
                    let (view, r) = (view.clone(), r.clone());
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        let (view, r) = (view.clone(), r.clone());
                        dialog
                            .title("Remove this rule?")
                            .description(format!("{} → {}", rules::condition(&r), rules::action(&r.then)))
                            .show_cancel(true)
                            .ok_text("Remove")
                            .on_ok(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| this.change(|f| f.remove_rule(i, &r), cx));
                                true
                            })
                    });
                }))
            },
        )
    }

    fn row(&self, i: usize, r: &Rule, n: usize, cx: &Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let caught = self.threads.iter().filter(|t| rules::matches(r, t)).count();
        let what = format!("{} → {}", rules::condition(r), rules::action(&r.then));
        let grip = div()
            .id(("grip", i))
            .cursor_grab()
            .child(octicon(Octicon::Grabber, p.fg_muted))
            .on_drag(Dragged(i, r.clone()), |d, _, _, cx| cx.new(|_| d.clone()));
        let edit = icon_button(("edit", i), Octicon::Pencil, "Edit rule", p)
            .on_click(move |_, _, cx| open(Route::InboxRule { index: Some(i), from: String::new() }, cx));
        let expected = r.clone();
        let switch =
            Switch::new(("enabled", i)).checked(r.enabled).on_click(cx.listener(move |this, on: &bool, _, cx| {
                this.change(|file| file.set_rule_enabled(i, &expected, *on), cx);
            }));
        let line = self.target.filter(|(at, _)| *at == i && cx.has_active_drag()).map(|(_, after)| {
            let line = div().absolute().left_0().right_0().h(px(2.)).bg(color(p.border_accent_emphasis));
            if after { line.bottom_0() } else { line.top_0() }
        });
        hstack(12.)
            .id(("rule", i))
            .relative()
            .p(px(12.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(grip)
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .when(!r.name.is_empty(), |d| d.child(strong(r.name.clone()).truncate()))
                    .child(div().truncate().text_color(color(p.fg_muted)).child(what)),
            )
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("catches {caught} now")))
            .child(switch)
            .child(edit)
            .child(Self::menu(i, r.clone(), n, cx))
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Dragged>, _, cx| {
                if e.bounds.contains(&e.event.position) {
                    let target = Some((i, e.event.position.y >= e.bounds.center().y));
                    if this.target != target {
                        this.target = target;
                        cx.notify()
                    }
                }
            }))
            .on_drop(cx.listener(move |this, d: &Dragged, _, cx| {
                let at = i + usize::from(this.target.take() == Some((i, true)));
                this.change(|f| f.move_rule(d.0, &d.1, (at < n).then_some(at)), cx);
            }))
            .children(line)
    }
}

impl Focusable for RulesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Page for RulesPage {
    fn title(&self, _: &App) -> SharedString {
        "Inbox rules".into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Filter, cx.palette().fg_muted)
    }
    fn route(&self) -> Option<Route> {
        Some(Route::InboxRules)
    }
}
impl Render for RulesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let h = hub(cx).read(cx);
        let rules = &h.settings.rules;
        let new = Button::new("new-rule")
            .primary()
            .label("New rule")
            .on_click(|_, _, cx| open(Route::InboxRule { index: None, from: String::new() }, cx));
        let problems = h.settings_problems.iter().filter(|s| s.contains("rules"));
        let title =
            hstack(12.).child(octicon(Octicon::Filter, p.fg_muted)).child(heading("Inbox rules").flex_1()).child(new);
        let notices = self.error.iter().chain(problems).map(|s| {
            div()
                .p(px(12.))
                .rounded(px(6.))
                .bg(color(p.bg_danger_muted))
                .text_color(color(p.fg_danger))
                .child(s.clone())
        });
        let list = vstack(0.)
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .when(rules.is_empty(), |d| d.child(div().p(px(32.)).text_center().child("No inbox rules yet.")))
            .children(rules.iter().enumerate().map(|(i, r)| self.row(i, r, rules.len(), cx)));
        let help =
            "Rules only change what Oxel shows. Nothing is sent to GitHub, and removing a rule brings everything back.";
        let order =
            "Order only matters when two rules put a thread in different groups or both skip it. The first rule wins.";
        let body = vstack(16.)
            .child(title)
            .children(notices)
            .child(help)
            .child(div().text_color(color(p.fg_muted)).child(order))
            .child(list);
        frame(&self.focus, window, cx, body)
    }
}
