//! The list of themes. It says which one is under the pointer or the arrow keys, so the preview
//! on the page can show a theme before it is chosen.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Palette, Scrollbar, color, octicon, theme};

use crate::bits::hstack;

gpui_kit::actions!(theme_menu, [Next, Previous, Choose, Dismiss]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let here = Some("ThemeMenu");
    vec![
        key("down", Next, here, "Next theme", "Themes"),
        key("ctrl-n", Next, here, "Next theme", "Themes"),
        key("up", Previous, here, "Previous theme", "Themes"),
        key("ctrl-p", Previous, here, "Previous theme", "Themes"),
        key("enter", Choose, here, "Choose", "Themes"),
        key("space", Choose, here, "Choose", "Themes"),
        key("escape", Dismiss, here, "Dismiss menu", "Themes"),
    ]
}

const WIDTH: f32 = 268.;
const HEIGHT: f32 = 356.;

pub enum ThemeEvent {
    /// Under the pointer or the arrow keys now.
    Pointed(&'static Palette),
    Chosen(&'static str),
    Closed,
}

pub struct ThemeMenu {
    themes: Vec<&'static Palette>,
    chosen: &'static str,
    /// The one under the pointer or the arrow keys.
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
    pub fn new(chosen: &'static Palette, dark: bool, cx: &mut Context<Self>) -> Self {
        let themes: Vec<_> = theme::palettes().iter().filter(|p| p.dark == dark).collect();
        let at = themes.iter().position(|p| p.id == chosen.id).unwrap_or(0);
        let this = Self { themes, chosen: chosen.id, at, scroll: ScrollHandle::new(), focus: cx.focus_handle() };
        this.reveal();
        this
    }

    /// Two headings stand between the rows.
    fn reveal(&self) {
        let github = theme::is_github(self.themes[self.at].id);
        self.scroll.scroll_to_item(if self.at == 0 { 0 } else { self.at + if github { 1 } else { 2 } });
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        self.point(self.at.saturating_add_signed(by).min(self.themes.len() - 1), cx);
        self.reveal();
    }

    fn point(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.at != index {
            self.at = index;
            cx.emit(ThemeEvent::Pointed(self.themes[index]));
            cx.notify();
        }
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
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.point(index, cx)))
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
            .relative()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .rounded(px(12.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .shadow_lg()
            .overflow_hidden()
            .text_size(px(14.))
            .child(list)
            .child(Scrollbar::vertical(&self.scroll))
    }
}
