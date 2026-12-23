//! Settings, written to the settings file.

use std::path::PathBuf;

use gpui_kit::{prelude::*, *};
use settings::{Density, GroupBy, Mode};
use ui::{ActiveLook, Button, Disableable, Octicon, Sizable, Switch, color, octicon, theme::PALETTES};

use crate::{Page, SettingsChanged, bits::icon_button, hub, rules};

const MODES: &[(&str, &str, Mode)] =
    &[("System", "system", Mode::System), ("Light", "light", Mode::Light), ("Dark", "dark", Mode::Dark)];
const DENSITIES: &[(&str, &str, Density)] =
    &[("Comfortable", "comfortable", Density::Comfortable), ("Compact", "compact", Density::Compact)];
const GROUPS: &[(&str, &str, GroupBy)] = &[
    ("Date", "date", GroupBy::Date),
    ("Repository", "repository", GroupBy::Repository),
    ("None", "none", GroupBy::None),
];

pub struct SettingsPage {
    focus: FocusHandle,
}

impl SettingsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |_, _, _: &SettingsChanged, cx| cx.notify()).detach();
        Self { focus: cx.focus_handle() }
    }
}

impl Focusable for SettingsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SettingsPage {
    fn title(&self, _: &App) -> SharedString {
        "Settings".into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Gear, cx.palette().fg_muted)
    }
}

fn vstack(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn hstack(gap: f32) -> Div {
    div().flex().items_center().gap(px(gap))
}

fn card(pad: f32, bg: u32, border: u32, d: Div) -> Div {
    d.p(px(pad)).rounded(px(6.)).border_1().border_color(color(border)).bg(color(bg))
}

fn set(key: &[&str], value: impl Into<settings::Value>, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.set(key, value, cx));
}

fn section(title: &'static str, cx: &App) -> Div {
    let p = cx.palette();
    vstack(16.).child(
        div()
            .pb(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .text_size(px(20.))
            .line_height(px(28.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title),
    )
}

fn label(title: &'static str, desc: &'static str, disabled: bool, cx: &App) -> Div {
    let p = cx.palette();
    let (fg, muted) = if disabled { (p.fg_disabled, p.fg_disabled) } else { (p.fg_default, p.fg_muted) };
    vstack(2.)
        .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(color(fg)).child(title))
        .child(div().text_size(px(13.)).text_color(color(muted)).child(desc))
}

fn row(title: &'static str, desc: &'static str, disabled: bool, control: impl IntoElement, cx: &App) -> Div {
    hstack(16.).justify_between().child(label(title, desc, disabled, cx).flex_1().min_w_0()).child(control)
}

fn toggle_row(
    title: &'static str,
    desc: &'static str,
    key: &'static [&'static str],
    checked: bool,
    disabled: bool,
    cx: &App,
) -> Div {
    let switch =
        Switch::new(title).checked(checked).disabled(disabled).on_click(move |next: &bool, _, cx| set(key, *next, cx));
    row(title, desc, disabled, switch, cx)
}

fn segmented<T: Copy + PartialEq + 'static>(
    key: &'static [&'static str],
    current: T,
    options: &[(&'static str, &'static str, T)],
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
                .text_size(px(13.))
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

fn theme_picker(
    title: &'static str,
    desc: &'static str,
    key: &'static [&'static str],
    dark: bool,
    chosen: &str,
    cx: &App,
) -> Div {
    let accent = cx.palette().border_accent_emphasis;
    let cards = PALETTES.iter().filter(|pal| pal.dark == dark).enumerate().map(|(i, pal)| {
        let selected = pal.id == chosen;
        let dots = [pal.fg_open, pal.fg_done, pal.fg_closed].map(|c| div().size(px(8.)).rounded_full().bg(color(c)));
        let name =
            div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(color(pal.fg_default)).child(pal.name);
        vstack(8.)
            .id((title, i))
            .role(Role::Button)
            .aria_label(pal.name)
            .aria_selected(selected)
            .w(px(150.))
            .rounded(px(6.))
            .bg(color(pal.bg_default))
            .cursor_pointer()
            // Compensate 1px padding so the 2px accent border does not shift the card size.
            .map(|d| match selected {
                true => d.p(px(9.)).border_2().border_color(color(accent)),
                false => d.p(px(10.)).border_1().border_color(color(pal.border_default)),
            })
            .on_click(move |_, _, cx| set(key, pal.id, cx))
            .child(name)
            .child(hstack(6.).children(dots))
    });
    vstack(10.).child(label(title, desc, false, cx)).child(div().flex().flex_wrap().gap(px(8.)).children(cards))
}

fn stepper(name: &'static str, key: &'static [&'static str], value: f32, min: i32, max: i32) -> Div {
    let n = value.round() as i32;
    let btn = |idx: usize, icon: Octicon, tip: String, disabled: bool, next: i32| {
        Button::new((name, idx))
            .small()
            .icon(icon)
            .tooltip(tip)
            .disabled(disabled)
            .on_click(move |_, _, cx| set(key, f64::from(next), cx))
    };
    hstack(8.)
        .child(btn(0, Octicon::Dash, format!("Decrease {name}"), n <= min, (n - 1).max(min)))
        .child(div().w(px(36.)).text_center().font_weight(FontWeight::MEDIUM).child(format!("{n} px")))
        .child(btn(1, Octicon::Plus, format!("Increase {name}"), n >= max, (n + 1).min(max)))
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
        .children(problems.iter().map(|m| div().text_size(px(13.)).text_color(color(p.fg_default)).child(m.clone())))
}

fn rules_section(cx: &App) -> Div {
    let p = cx.palette();
    let hub = hub(cx).read(cx);
    let threads = hub.store.inbox(None).unwrap_or_default();
    let rows = hub.settings.rules.iter().enumerate().map(|(i, rule)| {
        let caught = threads.iter().filter(|t| rules::matches(rule, t)).count();
        let what = format!("{} \u{2192} {}", rules::condition(rule), rules::action(&rule.then));
        let name = if rule.name.is_empty() { what.clone() } else { rule.name.clone() };
        let change = move |enabled: Option<bool>, cx: &mut App| {
            crate::hub(cx).clone().update(cx, |hub, cx| hub.change_settings(|file| file.change_rule(i, enabled), cx));
        };
        hstack(12.)
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(div().truncate().text_size(px(13.)).text_color(color(p.fg_muted)).child(what)),
            )
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("catches {caught} now")))
            .child(Switch::new(("rule", i)).checked(rule.enabled).on_click(move |on, _, cx| change(Some(*on), cx)))
            .child(
                icon_button(("remove-rule", i), Octicon::Trash, "Remove rule", p)
                    .on_click(move |_, _, cx| change(None, cx)),
            )
    });
    let help = "To make one, search the inbox for what it should catch, then choose Save. Rules only change what you \
                see here, and removing one brings everything back.";
    section("Inbox rules", cx)
        .child(div().text_size(px(13.)).text_color(color(p.fg_muted)).child(help))
        .child(vstack(0.).children(rows))
}

fn settings_file_section(path: PathBuf, cx: &App) -> Div {
    let p = cx.palette();
    let path_box = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_family(cx.look().code_font.clone())
        .text_size(px(12.))
        .text_color(color(p.fg_default))
        .child(path.display().to_string());
    let open = Button::new("open-settings-file")
        .small()
        .label("Open settings file")
        .icon(Octicon::LinkExternal)
        .on_click(move |_, _, cx| cx.open_with_system(&path));
    section("Settings file", cx)
        .child(
            div().text_size(px(13.)).text_color(color(p.fg_muted)).child(
                "Keyboard shortcuts are edited directly in the settings file. Everything above is saved there too.",
            ),
        )
        .child(card(10., p.bg_muted, p.border_default, hstack(12.)).justify_between().child(path_box).child(open))
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let h = hub(cx).read(cx);
        let (s, problems, path) =
            (h.settings.clone(), h.settings_problems.clone(), h.settings_file.path().to_path_buf());
        let off = !s.alerts.enabled;
        let item = |t, d, c: Div| row(t, d, false, c, cx);
        let tog = |t, d, k, on, dis| toggle_row(t, d, k, on, dis, cx);

        let appearance = section("Appearance", cx)
            .child(item(
                "Theme mode",
                "Match macOS or pick light or dark.",
                segmented(&["theme", "mode"], s.theme.mode, MODES, cx),
            ))
            .child(theme_picker("Light theme", "Used in light mode.", &["theme", "light"], false, &s.theme.light, cx))
            .child(theme_picker("Dark theme", "Used in dark mode.", &["theme", "dark"], true, &s.theme.dark, cx))
            .child(item(
                "Density",
                "Adjust spacing in lists and toolbars.",
                segmented(&["density"], s.density, DENSITIES, cx),
            ));

        let text = section("Text", cx)
            .child(item(
                "Interface size",
                "Menus, lists and comments.",
                stepper("interface size", &["font", "size"], s.font.size, 10, 24),
            ))
            .child(item(
                "Code size",
                "Diffs and code blocks.",
                stepper("code size", &["font", "code_size"], s.font.code_size, 9, 24),
            ));

        let inbox = section("Inbox", cx)
            .child(item(
                "Group by",
                "How notifications are grouped.",
                segmented(&["inbox", "group_by"], s.inbox.group_by, GROUPS, cx),
            ))
            .child(tog(
                "Mark as read when opened",
                "Clear the unread dot on open.",
                &["inbox", "mark_read_on_open"],
                s.inbox.mark_read_on_open,
                false,
            ));

        let alerts = section("Alerts", cx)
            .child(tog("Enable alerts", "Show macOS notifications.", &["alerts", "enabled"], s.alerts.enabled, false))
            .child(tog(
                "Review requests",
                "When your review is requested.",
                &["alerts", "review_requests"],
                s.alerts.review_requests,
                off,
            ))
            .child(tog(
                "Mentions",
                "When you or your team are mentioned.",
                &["alerts", "mentions"],
                s.alerts.mentions,
                off,
            ))
            .child(tog(
                "Failed checks",
                "When checks fail on your pull requests.",
                &["alerts", "failed_checks"],
                s.alerts.failed_checks,
                off,
            ));

        let updates = section("Updates", cx).child(tog(
            "Check for updates",
            "Check for new versions of Oxel.",
            &["updates", "check"],
            s.updates.check,
            false,
        ));

        div().id("settings-page").track_focus(&self.focus).size_full().overflow_y_scroll().child(
            vstack(28.)
                .w_full()
                .max_w(px(760.))
                .mx_auto()
                .p(px(24.))
                .when(!problems.is_empty(), |d| d.child(problems_box(&problems, cx)))
                .child(appearance)
                .child(text)
                .child(inbox)
                .child(rules_section(cx))
                .child(alerts)
                .child(updates)
                .child(settings_file_section(path, cx)),
        )
    }
}
