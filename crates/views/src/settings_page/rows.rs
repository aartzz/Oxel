//! What every section of the settings is made of, so that all of them look and save alike.

use std::mem::take;

use gpui_kit::{component::Selectable as _, prelude::*, *};
use ui::{ActiveLook, Button, Disableable, Octicon, Switch, color, octicon};

use super::catalog;
use crate::{
    bits::{heading, hstack, vstack},
    hub,
};

/// In a wider column a switch is too far from its words.
const WIDTH: f32 = 752.;
/// What scrolls is cut off at its edges. This leaves room for the ring around what is in focus.
pub const EDGE: f32 = 4.;

pub fn set(key: &[&str], value: impl Into<settings::Value>, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.set(key, value, cx));
}

pub fn remove(key: &[&str], cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.change_settings(|file| file.remove(key), cx));
}

/// The groups of a section, which scroll as a whole. Above them is what's wrong in the settings
/// file, whichever section is open.
pub fn page(id: &'static str, groups: impl IntoIterator<Item = Div>, cx: &App) -> Stateful<Div> {
    page_filtered(id, groups, &[], cx)
}

/// Like [`page`], but omits problems listed in `hide_problems` (used when the section renders them itself).
pub fn page_filtered(
    id: &'static str,
    groups: impl IntoIterator<Item = Div>,
    hide_problems: &[String],
    cx: &App,
) -> Stateful<Div> {
    let problems: Vec<String> =
        hub(cx).read(cx).settings_problems.iter().filter(|p| !hide_problems.contains(p)).cloned().collect();
    let content = vstack(28.)
        .w_full()
        .max_w(px(WIDTH + 2. * EDGE))
        .px(px(EDGE))
        .pb(px(24.))
        .when(!problems.is_empty(), |d| d.child(problems_box(&problems, cx)))
        .children(groups);
    div().id(id).size_full().overflow_y_scroll().child(content)
}

fn problems_box(problems: &[String], cx: &App) -> Div {
    let p = cx.palette();
    let heading = hstack(8.)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(p.fg_danger))
        .child(octicon(Octicon::Alert, p.fg_danger))
        .child("Some settings were ignored");
    card(12., p.bg_danger_muted, p.border_danger_muted, vstack(6.))
        .child(heading)
        .children(problems.iter().map(|m| div().text_color(color(p.fg_default)).child(m.clone())))
}

/// Settings that belong together, below their heading.
pub fn group(title: &'static str, cx: &App) -> Div {
    let p = cx.palette();
    vstack(16.).child(div().pb(px(8.)).border_b_1().border_color(color(p.border_muted)).child(heading(title)))
}

pub fn card(pad: f32, bg: u32, border: u32, d: Div) -> Div {
    d.p(px(pad)).rounded(px(6.)).border_1().border_color(color(border)).bg(color(bg))
}

pub fn label(title: &'static str, desc: &'static str, disabled: bool, cx: &App) -> Div {
    let p = cx.palette();
    let (fg, muted) = if disabled { (p.fg_disabled, p.fg_disabled) } else { (p.fg_default, p.fg_muted) };
    vstack(2.)
        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(color(fg)).child(title))
        .child(div().text_color(color(muted)).child(desc))
}

pub fn row(title: &'static str, desc: &'static str, disabled: bool, control: impl IntoElement, cx: &App) -> Div {
    hstack(16.)
        .justify_between()
        .child(label(title, desc, disabled, cx).flex_1().min_w_0())
        .child(div().flex_none().child(control))
}

/// Decorates any setting row with `"Default: …"` and a `"Reset"` button when its value differs from default.
pub fn with_reset(key: &'static [&'static str], content: Div, cx: &App) -> Div {
    let Some(meta) = catalog::by_key(key) else { return content };
    if !(meta.is_changed)(&hub(cx).read(cx).settings) {
        return content;
    }
    let p = cx.palette();
    let reset = Button::new(SharedString::from(format!("reset-{}", meta.file_key)))
        .xsmall()
        .label("Reset")
        .accessibility_label(format!("Reset {} to default ({})", meta.title, meta.default_text))
        .on_click(move |_, _, cx| remove(key, cx));
    let bar = hstack(8.)
        .text_size(px(12.))
        .text_color(color(p.fg_muted))
        .child(format!("Default: {}", meta.default_text))
        .child(reset);
    vstack(4.).child(content).child(bar)
}

pub fn setting_row(
    key: &'static [&'static str],
    title: &'static str,
    desc: &'static str,
    disabled: bool,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    with_reset(key, row(title, desc, disabled, control, cx), cx)
}

pub fn toggle_row(
    title: &'static str,
    desc: &'static str,
    key: &'static [&'static str],
    checked: bool,
    disabled: bool,
    cx: &App,
) -> Div {
    let switch = Switch::new(title)
        .accessibility_label(title)
        .checked(checked)
        .disabled(disabled)
        .on_click(move |next: &bool, _, cx| set(key, *next, cx));
    with_reset(key, row(title, desc, disabled, switch, cx), cx)
}

/// A few choices next to each other: what each is called, what the settings file calls it, and its value.
pub fn segmented<T: Copy + PartialEq + 'static, V: Into<settings::Value> + Copy + 'static>(
    key: &'static [&'static str],
    current: T,
    options: &[(&'static str, V, T)],
    cx: &App,
) -> Div {
    let p = cx.palette();
    let id = key[key.len() - 1];
    card(2., p.bg_muted, p.border_default, hstack(2.)).children(options.iter().enumerate().map(
        |(i, &(text, val, item))| {
            let active = current == item;
            div()
                .id((id, i))
                .role(Role::Button)
                .aria_label(text)
                .aria_selected(active)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(4.))
                .cursor_pointer()
                .map(|d| match active {
                    true => d.bg(color(p.bg_default)).text_color(color(p.fg_default)).font_weight(FontWeight::SEMIBOLD),
                    false => d
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default)).bg(color(p.control_transparent_bg_hover))),
                })
                .on_click(move |_, _, cx| set(key, val, cx))
                .child(text)
        },
    ))
}

pub fn stepper(name: &'static str, key: &'static [&'static str], value: f32, min: i32, max: i32) -> Div {
    let n = value.round() as i32;
    let btn = |idx: usize, icon: Octicon, tip: String, disabled: bool, next: i32| {
        Button::new((name, idx))
            .small()
            .icon(icon)
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .disabled(disabled)
            .on_click(move |_, _, cx| set(key, f64::from(next), cx))
    };
    hstack(8.)
        .child(btn(0, Octicon::Dash, format!("Decrease {name}"), n <= min, (n - 1).max(min)))
        .child(div().w(px(36.)).text_center().font_weight(FontWeight::MEDIUM).child(format!("{n} px")))
        .child(btn(1, Octicon::Plus, format!("Increase {name}"), n >= max, (n + 1).min(max)))
}

pub fn int_stepper(name: &'static str, key: &'static [&'static str], value: i32, min: i32, max: i32) -> Div {
    let n = value.clamp(min, max);
    let btn = |idx: usize, icon: Octicon, tip: String, disabled: bool, next: i32| {
        Button::new((name, idx))
            .small()
            .icon(icon)
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .disabled(disabled)
            .on_click(move |_, _, cx| set(key, i64::from(next), cx))
    };
    hstack(8.)
        .child(btn(0, Octicon::Dash, format!("Decrease {name}"), n <= min, (n - 1).max(min)))
        .child(div().w(px(36.)).text_center().font_weight(FontWeight::MEDIUM).child(n.to_string()))
        .child(btn(1, Octicon::Plus, format!("Increase {name}"), n >= max, (n + 1).min(max)))
}

/// Where the settings file is, and a button that opens it.
pub fn settings_file(cx: &App) -> Div {
    let p = cx.palette();
    let path = hub(cx).read(cx).settings_file.path().to_path_buf();
    let shown = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_family(cx.look().code_font.clone())
        .text_size(px(12.))
        .text_color(color(p.fg_default))
        .child(path.display().to_string());
    let open = Button::new("open-settings-file")
        .small()
        .accessibility_label("Open settings file")
        .label("Open settings file")
        .icon(Octicon::LinkExternal)
        .on_click(move |_, _, cx| cx.open_with_system(&path));
    card(10., p.bg_muted, p.border_default, hstack(12.)).justify_between().child(shown).child(open)
}

/// The menu that is open in a section, and whether it was when the mouse went down on its button.
pub struct OpenMenu<K> {
    open: Option<(K, AnyView)>,
    was_open: bool,
}

impl<K> OpenMenu<K> {
    pub fn none() -> Self {
        Self { open: None, was_open: false }
    }

    pub fn show(&mut self, setting: K, menu: AnyView) {
        self.open = Some((setting, menu));
    }

    pub fn close(&mut self) {
        self.open = None;
    }
}

/// A section with settings that have more to choose from than fits next to each other.
pub trait HasMenus: Sized + 'static {
    /// Says which of its settings a menu is for.
    type Setting: Copy + PartialEq + 'static;

    fn menu(&mut self) -> &mut OpenMenu<Self::Setting>;
    fn open_menu(&mut self, setting: Self::Setting, window: &mut Window, cx: &mut Context<Self>);
}

/// A setting whose button opens a menu below it.
pub fn menu_row<S: HasMenus>(
    menu: &OpenMenu<S::Setting>,
    setting: S::Setting,
    title: &'static str,
    help: &'static str,
    button: Button,
    cx: &mut Context<S>,
) -> Div {
    let menu = menu.open.as_ref().filter(|(open, _)| *open == setting).map(|(_, menu)| menu.clone());
    let button =
        button.dropdown_caret(true).selected(menu.is_some()).on_click(cx.listener(move |this, _, window, cx| {
            // The same press closed it.
            if !take(&mut this.menu().was_open) {
                this.open_menu(setting, window, cx);
            }
        }));
    let menu = menu.map(|menu| {
        let menu = anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(menu);
        div().absolute().top(px(36.)).right_0().child(deferred(menu).with_priority(1))
    });
    let button = div()
        .relative()
        .capture_any_mouse_down(cx.listener(move |this, _, _, _| {
            let menu = this.menu();
            menu.was_open = menu.open.as_ref().is_some_and(|(open, _)| *open == setting);
        }))
        .child(button)
        .children(menu);
    row(title, help, false, button, cx)
}
