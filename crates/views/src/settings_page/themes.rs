//! The list of themes, with a small piece of Oxel next to it. The piece is drawn in the theme
//! under the pointer or the arrow keys, so a theme can be seen before it is chosen.

use gpui_kit::{prelude::*, *};
use ui::{Accent, ActiveLook, Octicon, Palette, Scrollbar, color, emblem_on, octicon, theme};

use crate::bits::{hstack, subheading, vstack};

gpui_kit::actions!(theme_menu, [Next, Previous, Choose, Dismiss]);

pub fn bind_keys(cx: &mut App) {
    let here = Some("ThemeMenu");
    cx.bind_keys([
        KeyBinding::new("down", Next, here),
        KeyBinding::new("ctrl-n", Next, here),
        KeyBinding::new("up", Previous, here),
        KeyBinding::new("ctrl-p", Previous, here),
        KeyBinding::new("enter", Choose, here),
        KeyBinding::new("space", Choose, here),
        KeyBinding::new("escape", Dismiss, here),
    ]);
}

const LIST: f32 = 268.;
const PREVIEW: f32 = 400.;
const HEIGHT: f32 = 356.;

pub enum ThemeEvent {
    Chosen(&'static str),
    Closed,
}

pub struct ThemeMenu {
    themes: Vec<&'static Palette>,
    chosen: &'static str,
    accent: Accent,
    /// The one that is previewed.
    at: usize,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<ThemeEvent> for ThemeMenu {}

impl Focusable for ThemeMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ThemeMenu {
    pub fn new(chosen: &'static Palette, dark: bool, accent: Accent, cx: &mut Context<Self>) -> Self {
        let themes: Vec<_> = theme::palettes().iter().filter(|p| p.dark == dark).collect();
        let at = themes.iter().position(|p| p.id == chosen.id).unwrap_or(0);
        let this =
            Self { themes, chosen: chosen.id, accent, at, scroll: ScrollHandle::new(), focus: cx.focus_handle() };
        this.reveal();
        this
    }

    /// Two headings stand between the rows.
    fn reveal(&self) {
        let github = theme::is_github(self.themes[self.at].id);
        self.scroll.scroll_to_item(if self.at == 0 { 0 } else { self.at + if github { 1 } else { 2 } });
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.at = self.at.saturating_add_signed(by).min(self.themes.len() - 1);
        self.reveal();
        cx.notify();
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = cx.palette();
        let theme = self.themes[index];
        let chosen = theme.id == self.chosen;
        hstack(8.)
            .id(theme.id)
            .role(Role::ListItem)
            .aria_label(theme.name)
            .aria_selected(chosen)
            // The longest names take two lines.
            .min_h(px(32.))
            .py(px(6.))
            .flex_none()
            .px(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(index == self.at, |d| d.bg(color(p.control_transparent_bg_hover)))
            // Not `hover`: rows that scroll by under a resting pointer would take the place of
            // the one the arrow keys are on.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.at != index {
                    this.at = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ThemeEvent::Chosen(theme.id))))
            .child(swatch(theme))
            .child(div().flex_1().min_w_0().line_height(px(20.)).child(theme.name))
            .when(chosen, |d| d.child(octicon(Octicon::Check, p.fg_default)))
    }
}

/// A theme in a few points: its page, with its colors for open, merged and closed.
pub fn swatch(theme: &Palette) -> Div {
    let dot = |hex: u32| div().size(px(5.)).rounded_full().bg(color(hex));
    hstack(2.)
        .flex_none()
        .h(px(16.))
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(color(theme.border_default))
        .bg(color(theme.bg_default))
        .children([theme.fg_open, theme.fg_done, theme.fg_closed].map(dot))
}

impl Render for ThemeMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let heading = |text: &'static str| {
            div()
                .flex_none()
                .px(px(8.))
                .pt(px(8.))
                .pb(px(4.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.fg_muted))
                .child(text)
                .into_any_element()
        };
        let mut rows = vec![heading("GitHub")];
        for index in 0..self.themes.len() {
            if index > 0 && theme::is_github(self.themes[index - 1].id) && !theme::is_github(self.themes[index].id) {
                rows.push(heading("Others"));
            }
            rows.push(self.row(index, cx).into_any_element());
        }
        let shown = self.accent.applied(self.themes[self.at]);
        let list = div()
            .id("themes")
            .role(Role::List)
            .size_full()
            .px(px(8.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows);
        div()
            .id("theme-menu")
            .occlude()
            .key_context("ThemeMenu")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Choose, _, cx| cx.emit(ThemeEvent::Chosen(this.themes[this.at].id))))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(ThemeEvent::Closed)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(ThemeEvent::Closed)))
            .flex()
            .h(px(HEIGHT))
            .rounded(px(12.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .overflow_hidden()
            .text_size(px(14.))
            .child(
                div().relative().flex_none().w(px(LIST)).h_full().child(list).child(Scrollbar::vertical(&self.scroll)),
            )
            .child(
                div()
                    .flex_none()
                    .p(px(12.))
                    .border_l_1()
                    .border_color(color(p.border_muted))
                    .child(preview(&shown, cx)),
            )
    }
}

/// A small piece of Oxel in a theme that isn't the one in use: tabs and header, a list with an
/// open and a merged pull request, the main button, a diff and the contribution graph.
fn preview(p: &Palette, cx: &App) -> impl IntoElement + use<> {
    let (fg, muted) = (color(p.fg_default), color(p.fg_muted));
    let small = || div().text_size(px(12.)).line_height(px(18.));

    let tab = |icon, tint: u32, text: &'static str, open: bool| {
        let lit = fg.opacity(if p.dark { 0.13 } else { 0.09 });
        hstack(6.)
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
    let top =
        small().bg(color(p.bg_inset)).border_b_1().border_color(color(p.border_default)).child(tabs).child(header);

    let button = |text: &'static str, words: u32, background: u32, border: u32| {
        hstack(0.)
            .flex_none()
            .h(px(24.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(border))
            .bg(color(background))
            .text_color(color(words))
            .font_weight(FontWeight::MEDIUM)
            .child(text)
    };
    let title = small()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(subheading("Pull requests").text_size(px(14.)))
        .child(div().flex_1())
        .child(button("Labels", p.button_default_fg_rest, p.button_default_bg_rest, p.button_default_border_rest))
        .child(button("New", p.button_primary_fg_rest, p.button_primary_bg_rest, p.button_primary_border_rest));

    let pull = |icon, tint: u32, text: &'static str, more: &'static str, last: bool| {
        hstack(8.)
            .px(px(10.))
            .py(px(5.))
            .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(octicon(icon, tint).size(px(14.)))
            .child(
                vstack(0.)
                    .flex_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(text))
                    .child(div().text_color(muted).child(more)),
            )
    };
    let boxed = || div().rounded(px(6.)).border_1().border_color(color(p.border_default)).overflow_hidden();
    let pulls = boxed()
        .text_size(px(12.))
        .line_height(px(17.))
        .child(pull(Octicon::GitPullRequest, p.fg_open, "Refuel in orbit", "#42 opened 3 days ago by ada", false))
        .child(pull(Octicon::GitMerge, p.fg_done, "Count down from ten", "#41 merged last week", true));

    // `(what, color)` for every word of a line.
    let line = |number: &'static str, colors: Option<(u32, u32)>, words: &[(&'static str, u32)]| {
        let (background, gutter) = colors.unwrap_or((p.bg_default, p.bg_default));
        div()
            .flex()
            .h(px(18.))
            .bg(color(background))
            .child(
                div().w(px(28.)).pr(px(8.)).flex_none().text_right().bg(color(gutter)).text_color(muted).child(number),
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
    let diff = boxed()
        .font_family(cx.look().code_font.clone())
        .text_size(px(11.))
        .line_height(px(18.))
        .child(line("7", None, &[("fn\u{a0}", keyword), ("launch", entity), ("() {", plain)]))
        .child(line("8", removed, &[("\u{a0}\u{a0}countdown", entity), ("(", plain), ("3", number), (");", plain)]))
        .child(line(
            "8",
            added,
            &[
                ("\u{a0}\u{a0}countdown", entity),
                ("(", plain),
                ("10", number),
                (", ", plain),
                ("\"go\"", string),
                (");", plain),
            ],
        ))
        .child(line("9", None, &[("}\u{a0}", plain), ("// and up", p.prettylights_syntax_comment)]));

    let steps = [
        p.contribution_default_bg_0,
        p.contribution_default_bg_1,
        p.contribution_default_bg_2,
        p.contribution_default_bg_3,
        p.contribution_default_bg_4,
    ];
    // Any order that looks like someone's weeks.
    let days = [0, 1, 0, 2, 3, 1, 0, 0, 2, 4, 3, 1, 2, 0, 1, 3, 4, 2, 1, 0, 2, 3, 1, 4, 2, 0, 1, 2];
    let graph = hstack(3.).children(days.map(|day| div().size(px(10.)).rounded(px(2.)).bg(color(steps[day]))));

    vstack(0.)
        .id("preview")
        .role(Role::Image)
        .aria_label(format!("Oxel in {}", p.name))
        .w(px(PREVIEW))
        .h_full()
        .rounded(px(8.))
        .border_1()
        .border_color(color(p.border_default))
        .overflow_hidden()
        .bg(color(p.bg_default))
        .text_color(fg)
        .child(top)
        .child(vstack(12.).p(px(12.)).child(title).child(pulls).child(diff).child(graph))
}
