//! A small piece of Oxel that always stands in the section Appearance and shows every choice about the
//! look: also a theme or an accent that is only pointed at, before it is chosen.

use gpui_kit::{prelude::*, *};
use settings::{Density, Mode, Settings};
use ui::{Accent, ActiveLook, Octicon, Palette, color, emblem_on, octicon, theme};

use super::appearance::Appearance;
use crate::{
    bits::{hstack, vstack},
    hub,
    profile::graph,
};

pub const WIDTH: f32 = 400.;
// Both are fixed, so the settings stay where they are while a size changes. What gets too big is
// cut off at the bottom, as in a window.
const TALL: f32 = 500.;
const FLAT: f32 = 288.;

/// How the preview is laid out: a column next to the settings, or a band above them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Tall,
    Flat,
}

/// What the preview shows in place of the settings. None of it is ever written to the file.
pub struct Trying {
    /// Light or dark, once the user picked one here. Else what the app is.
    pub side: Option<bool>,
    /// The one under the pointer in the open menu.
    pub theme: Option<&'static Palette>,
    /// Font under the pointer in an open font menu: `Some(None)` previews the default.
    pub ui_font: Option<Option<SharedString>>,
    pub code_font: Option<Option<SharedString>>,
    accent: Option<Accent>,
    mode: Mode,
}

impl Trying {
    pub fn new(cx: &App) -> Self {
        Self {
            side: None,
            theme: None,
            ui_font: None,
            code_font: None,
            accent: None,
            mode: hub(cx).read(cx).settings.theme.mode,
        }
    }

    /// The settings changed. With another mode the preview goes along again.
    pub fn follow(&mut self, cx: &App) {
        let mode = hub(cx).read(cx).settings.theme.mode;
        if self.mode != mode {
            (self.mode, self.side) = (mode, None);
        }
    }

    pub fn point_accent(&mut self, accent: Accent, over: bool, cx: &mut Context<Appearance>) {
        // The next circle may say that it is under the pointer before this one says that it isn't.
        if over {
            self.accent = Some(accent);
        } else if self.accent == Some(accent) {
            self.accent = None;
        }
        cx.notify();
    }

    fn accent(&self, settings: &settings::Theme) -> Accent {
        self.accent.or(Accent::parse(&settings.accent)).unwrap_or_default()
    }

    /// The theme on show, with its accent.
    pub fn palette(&self, settings: &settings::Theme, cx: &App) -> Palette {
        let dark = self.side.unwrap_or(cx.palette().dark);
        let chosen = theme::choose(if dark { &settings.dark } else { &settings.light }, dark);
        self.accent(settings).applied(self.theme.unwrap_or(chosen), settings.accent_links)
    }
}

impl Appearance {
    pub(super) fn preview(&self, settings: &Settings, shape: Shape, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let shown = self.trying.palette(&settings.theme, cx);
        let side = |text: &'static str, dark: bool| {
            let on = shown.dark == dark;
            div()
                .id(text)
                .role(Role::Button)
                .aria_label(format!("Preview in {}", text.to_lowercase()))
                .aria_selected(on)
                .px(px(8.))
                .py(px(2.))
                .rounded(px(6.))
                .cursor_pointer()
                .map(|d| match on {
                    true => d.bg(color(p.bg_neutral_muted)).font_weight(FontWeight::SEMIBOLD),
                    false => d
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)).text_color(color(p.fg_default))),
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.trying.side = Some(dark);
                    cx.notify();
                }))
                .child(text)
        };
        let bar = hstack(4.)
            .text_size(px(12.))
            .line_height(px(18.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Preview"))
            .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(shown.name))
            .child(side("Light", false))
            .child(side("Dark", true));
        vstack(8.).child(bar).child(oxel(
            &shown,
            self.trying.accent(&settings.theme),
            &self.trying,
            settings,
            shape,
            cx,
        ))
    }
}

/// Tabs and header, a list with an unread and a merged pull request, the main button, the
/// contribution graph and a diff, in a theme that needn't be the one in use.
fn oxel(
    p: &Palette,
    accent: Accent,
    trying: &Trying,
    settings: &Settings,
    shape: Shape,
    cx: &App,
) -> impl IntoElement + use<> {
    let (fg, muted) = (color(p.fg_default), color(p.fg_muted));
    let look = ui::Look { code_ligatures: settings.font.ligatures, ..ui::Look::default() };
    let ui_font = match &trying.ui_font {
        Some(Some(name)) => name.clone(),
        Some(None) => look.ui_font.clone(),
        None => ui::fonts::resolve(settings.font.ui.as_deref(), look.ui_font.clone(), cx),
    };
    let code_font = match &trying.code_font {
        Some(Some(name)) => name.clone(),
        Some(None) => look.code_font.clone(),
        None => ui::fonts::resolve(settings.font.code.as_deref(), look.code_font.clone(), cx),
    };
    // A bit smaller than in the app, but every step shows.
    let text = settings.font.size * 12. / 14.;
    let code = settings.font.code_size * 11. / 12.;
    let compact = settings.density == Density::Compact;
    let body = match shape {
        Shape::Tall => div().flex().flex_col().gap(px(12.)),
        Shape::Flat => div().flex().gap(px(16.)),
    };
    let inside = WIDTH - 2. * 13.;
    let room = if shape == Shape::Tall { inside } else { 355. };
    let half = || vstack(12.).when(shape == Shape::Flat, |d| d.flex_1().min_w_0());
    div()
        .id("preview")
        .role(Role::Image)
        .aria_label(format!("Preview: Oxel in {}", p.name))
        .w_full()
        .h(px(if shape == Shape::Tall { TALL } else { FLAT }))
        .rounded(px(8.))
        .border_1()
        .border_color(color(p.border_default))
        .overflow_hidden()
        .bg(color(p.bg_default))
        .text_color(fg)
        .font_family(ui_font)
        .child(top(p, text.min(14.)))
        .child(body.p(px(12.)).child(half().child(title(p, text)).child(pulls(p, text, compact))).child(
            half().child(graph::sample(graph::style(settings.theme.graph), p, accent, room)).child(diff(
                p,
                code,
                code_font,
                look.code_features(),
                muted,
            )),
        ))
}

fn top(p: &Palette, text: f32) -> Div {
    let (fg, muted) = (color(p.fg_default), color(p.fg_muted));
    let tab = |icon, tint: u32, text: &'static str, open: bool| {
        let lit = fg.opacity(if p.dark { 0.13 } else { 0.09 });
        hstack(6.)
            .flex_none()
            .h(px(24.))
            .px(px(8.))
            .rounded(px(6.))
            .text_color(if open { fg } else { muted })
            .when(open, |d| d.bg(lit))
            .child(octicon(icon, tint).size(px(12.)))
            .child(text)
    };
    let light = |hex: u32| div().size(px(8.)).rounded_full().bg(color(hex));
    let tabs = hstack(4.)
        .h(px(32.))
        .px(px(10.))
        .child(hstack(5.).pr(px(6.)).children([0xff5f_57ff, 0xfebc_2eff, 0x28c8_40ff].map(light)))
        .child(tab(Octicon::Inbox, p.fg_muted, "3", false))
        .child(tab(Octicon::Repo, p.fg_muted, "rocket", true))
        .child(tab(Octicon::GitPullRequest, p.fg_open, "Refuel in orbit", false));
    let search = hstack(6.)
        .h(px(24.))
        .w(px(110.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .text_color(muted)
        .child(octicon(Octicon::Search, p.fg_muted).size(px(12.)))
        .child("Search…");
    let header = hstack(8.)
        .h(px(36.))
        .px(px(10.))
        .child(emblem_on(p.dark, 20.))
        .child(
            hstack(4.)
                .child("acme")
                .child(div().text_color(muted).child("/"))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("rocket")),
        )
        .child(div().flex_1())
        .child(search);
    div()
        .text_size(px(text))
        .line_height(px(18.))
        .bg(color(p.bg_inset))
        .border_b_1()
        .border_color(color(p.border_default))
        .child(tabs)
        .child(header)
}

fn title(p: &Palette, text: f32) -> Div {
    let button = |words: &'static str, tint: u32, background: u32, border: u32| {
        hstack(0.)
            .flex_none()
            .h(px(text + 12.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(border))
            .bg(color(background))
            .text_color(color(tint))
            .font_weight(FontWeight::MEDIUM)
            .child(words)
    };
    hstack(6.)
        .text_size(px(text))
        .line_height(px((text * 1.45).round()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(text * 7. / 6.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Pull requests"),
        )
        .child(button("Labels", p.button_default_fg_rest, p.button_default_bg_rest, p.button_default_border_rest))
        .child(button("New", p.button_primary_fg_rest, p.button_primary_bg_rest, p.button_primary_border_rest))
}

fn boxed(p: &Palette) -> Div {
    div().rounded(px(6.)).border_1().border_color(color(p.border_default)).overflow_hidden()
}

fn pulls(p: &Palette, text: f32, compact: bool) -> Div {
    let muted = color(p.fg_muted);
    let pull = |icon, tint: u32, title: &'static str, more: &'static str, link: &'static str, unread: bool| {
        hstack(8.)
            .px(px(10.))
            .py(px(if compact { 2. } else { 7. }))
            .when(unread, |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(div().flex_none().size(px(7.)).rounded_full().when(unread, |d| d.bg(color(p.bg_accent_emphasis))))
            .child(octicon(icon, tint).size(px(14.)))
            .child(
                vstack(0.)
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(
                        hstack(0.)
                            .text_color(muted)
                            .child(div().flex_none().child(more))
                            .child(div().min_w_0().truncate().text_color(color(p.fg_link)).child(link)),
                    ),
            )
    };
    boxed(p)
        .text_size(px(text))
        .line_height(px((text * 1.45).round()))
        .child(pull(Octicon::GitPullRequest, p.fg_open, "Refuel in orbit", "#42 by ada, fixes\u{a0}", "#40", true))
        .child(pull(Octicon::GitMerge, p.fg_done, "Count down from ten", "#41 by grace, fixes\u{a0}", "#38", false))
}

fn diff(p: &Palette, text: f32, font: SharedString, features: FontFeatures, muted: Hsla) -> Div {
    let high = px((text * 1.64).round());
    // `(what, color)` for every word of a line.
    let line = |number: &'static str, colors: Option<(u32, u32)>, words: &[(&'static str, u32)]| {
        let (background, gutter) = colors.unwrap_or((p.bg_default, p.bg_default));
        div()
            .flex()
            .h(high)
            .bg(color(background))
            .child(
                div()
                    .w(px(text * 2.6))
                    .pr(px(8.))
                    .flex_none()
                    .text_right()
                    .bg(color(gutter))
                    .text_color(muted)
                    .child(number),
            )
            .child(
                div()
                    .flex()
                    .pl(px(8.))
                    .children(words.iter().map(|(text, hex)| div().flex_none().text_color(color(*hex)).child(*text))),
            )
    };
    let (keyword, entity) = (p.prettylights_syntax_keyword, p.prettylights_syntax_entity);
    let (number, string) = (p.prettylights_syntax_constant, p.prettylights_syntax_string);
    let plain = p.fg_default;
    let removed = Some((p.diff_blob_deletion_line_bg, p.diff_blob_deletion_num_bg));
    let added = Some((p.diff_blob_addition_line_bg, p.diff_blob_addition_num_bg));
    let new = [
        ("\u{a0}\u{a0}countdown", entity),
        ("(", plain),
        ("10", number),
        (", ", plain),
        ("\"go\"", string),
        (");", plain),
    ];
    boxed(p)
        .font_family(font)
        .font_features(features)
        .text_size(px(text))
        .line_height(high)
        .child(line(
            "7",
            None,
            &[("fn\u{a0}", keyword), ("launch", entity), ("() -> ", plain), ("bool", keyword), (" {", plain)],
        ))
        .child(line(
            "8",
            removed,
            &[("\u{a0}\u{a0}countdown", entity), ("(", plain), ("3", number), (") != ", plain), ("0", number)],
        ))
        .child(line("8", added, &new))
        .child(line("9", None, &[("}\u{a0}", plain), ("// and up", p.prettylights_syntax_comment)]))
}
